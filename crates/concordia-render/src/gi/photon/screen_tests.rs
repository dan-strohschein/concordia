//! The screen tracer (M9 9.5c) against a depth buffer of known geometry: ground and boxes seen by
//! a camera, their depth computed on the CPU, so each hit can be checked against the exact one.

use std::num::NonZeroU32;

use concordia_core::math::{Mat4, Vec3, Vec4};
use concordia_render_types::view_matrix;
use concordia_rhi::{
    BufferDesc, BufferUsage, Command, CommandList, Device, Format, MemoryLocation, Texture,
    TextureDesc, TextureUsage, transfer,
};

use super::tracer::{Ray, ScreenTracer, ScreenView, TRACE_PENDING, TraceScene};
use crate::{Projection, View};

const SIZE: u32 = 128;
const EYE: Vec3 = Vec3::new(0.0, 2.0, 4.0);
const TARGET: Vec3 = Vec3::new(0.0, 0.5, -1.0);
/// The boxes the depth buffer sees (centre, size): a ground slab and two blocks.
const BOXES: [(Vec3, Vec3); 3] = [
    (Vec3::new(0.0, -0.1, 0.0), Vec3::new(8.0, 0.2, 8.0)),
    (Vec3::new(1.2, 0.5, -1.0), Vec3::new(1.0, 1.0, 1.0)),
    (Vec3::new(-1.3, 0.75, -2.0), Vec3::new(0.8, 1.5, 0.8)),
];

/// The nearest box hit along a ray, and its distance.
fn cast(o: Vec3, d: Vec3) -> Option<f32> {
    BOXES
        .iter()
        .filter_map(|(c, s)| {
            let (lo, hi) = (*c - *s / 2.0, *c + *s / 2.0);
            let inv = d.recip();
            let (a, b) = ((lo - o) * inv, (hi - o) * inv);
            let (near, far) = (a.min(b).max_element(), a.max(b).min_element());
            (near <= far && far > 0.0).then_some(near.max(0.0))
        })
        .reduce(f32::min)
}

/// The camera's world → clip.
fn view_proj() -> Mat4 {
    let view = View {
        eye: EYE,
        target: TARGET,
        projection: Projection::default(),
    };
    let proj = view.projection.matrix(1.0).unwrap();
    proj * view_matrix(&view.world_matrix().unwrap())
}

/// The depth buffer (reverse-Z, row by row) of the boxes; far (0) where nothing is.
fn depth(vp: &Mat4) -> Vec<f32> {
    let inv = vp.inverse();
    (0..SIZE * SIZE)
        .map(|i| {
            let (x, y) = (i % SIZE, i / SIZE);
            let ndc = Vec4::new(
                (x as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0,
                1.0 - (y as f32 + 0.5) / SIZE as f32 * 2.0,
                1.0,
                1.0,
            );
            let near = inv * ndc;
            let dir = (near.truncate() / near.w - EYE).normalize();
            cast(EYE, dir).map_or(0.0, |t| {
                let c = *vp * (EYE + dir * t).extend(1.0);
                c.z / c.w
            })
        })
        .collect()
}

/// `values` as an `R32Float` texture.
fn upload_depth(device: &dyn Device, values: &[f32]) -> Texture {
    let side = NonZeroU32::new(SIZE).unwrap();
    let texture = device
        .create_texture(&TextureDesc {
            width: side,
            height: side,
            format: Format::R32Float,
            usage: TextureUsage::SAMPLED | TextureUsage::BINDLESS | TextureUsage::COPY_DST,
            label: "test depth".into(),
            ..TextureDesc::default()
        })
        .unwrap();
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    let staging = device
        .create_buffer(&BufferDesc {
            size: std::num::NonZeroU64::new(bytes.len() as u64).unwrap(),
            usage: BufferUsage::COPY_SRC,
            memory: MemoryLocation::Upload,
            label: "test depth staging".into(),
        })
        .unwrap();
    device.write_buffer(staging, 0, &bytes).unwrap();
    let mut list = CommandList::new("test depth");
    list.push(Command::CopyBufferToTexture {
        src: staging,
        offset: 0,
        bytes_per_row: SIZE * 4,
        dst: texture,
        mip: 0,
        region: None,
    });
    transfer::submit_and_wait(device, &list).unwrap();
    device.destroy_buffer(staging);
    texture
}

/// The screen tracer over the depth buffer, with no world scene behind it (hits read no cards).
fn traced(rays: &[Ray]) -> Option<Vec<[f32; 4]>> {
    let device = crate::test_gpu::device()?;
    let vp = view_proj();
    let texture = upload_depth(device.as_ref(), &depth(&vp));
    let view = ScreenView {
        view_proj: vp,
        size: [SIZE, SIZE],
        depth: device.texture_index(texture).unwrap().0,
        thickness: 0.3,
    };
    let tracer = ScreenTracer::new(device.as_ref(), &crate::test_gpu::compiler()).unwrap();
    let hits = tracer
        .trace(device.as_ref(), &TraceScene::empty(), &view, rays)
        .unwrap();
    device.destroy_texture(texture);
    Some(hits)
}

/// Whether the point `t` along `ray` is what the camera sees at its pixel: in the frame and not
/// behind something.
fn visible(ray: &Ray, t: f32) -> bool {
    let p = ray.origin + ray.dir * t;
    let c = view_proj() * p.extend(1.0);
    let in_frame = c.w > 0.0 && (c.x / c.w).abs() < 1.0 && (c.y / c.w).abs() < 1.0;
    let to = (p - EYE).normalize();
    in_frame && cast(EYE, to).is_some_and(|s| (EYE + to * s).distance(p) < 0.02)
}

#[test]
fn screen_trace_hits_match_depth_buffer_geometry() {
    // From visible ground points toward the blocks' visible faces.
    let mut rays = Vec::new();
    for i in 0..48 {
        let from = Vec3::new(-2.0 + 0.1 * i as f32, 0.05, 0.5 + 0.02 * i as f32);
        let to = if i % 2 == 0 { BOXES[1].0 } else { BOXES[2].0 };
        rays.push(Ray::new(from, to - from, 6.0));
    }
    let Some(hits) = traced(&rays) else {
        return;
    };
    let mut checked = 0;
    for (ray, h) in rays.iter().zip(&hits) {
        let Some(t) = cast(ray.origin, ray.dir) else {
            continue;
        };
        // The hit, and the ground point the ray starts 5 cm above, are both in view.
        let ground = Ray::new(ray.origin - Vec3::Y * 0.05, Vec3::Y, 1.0);
        if !visible(ray, t) || !visible(&ground, 0.0) {
            continue;
        }
        assert!(
            h[3] >= 0.0,
            "{ray:?}: the visible hit at {t} m was missed: {h:?}"
        );
        assert!(
            (h[3] - t).abs() <= 0.1,
            "{ray:?}: screen hit at {}, the geometry at {t}",
            h[3]
        );
        checked += 1;
    }
    assert!(checked > 20, "{checked} rays checked");
}

#[test]
fn rays_leaving_the_screen_stay_pending() {
    let rays = [
        // Up and out of the view.
        Ray::new(Vec3::new(0.0, 0.05, 0.0), Vec3::new(0.0, 1.0, 0.3), 10.0),
        // Back toward and past the camera.
        Ray::new(Vec3::new(0.0, 0.05, 0.0), Vec3::new(0.1, 0.4, 1.0), 10.0),
        // Sideways out of the frame, over the ground.
        Ray::new(Vec3::new(0.5, 0.3, 0.0), Vec3::new(1.0, 0.0, 0.0), 20.0),
    ];
    let Some(hits) = traced(&rays) else {
        return;
    };
    for (ray, h) in rays.iter().zip(&hits) {
        assert_eq!(
            h[3], TRACE_PENDING,
            "{ray:?} is left to the next tracer: {h:?}"
        );
    }
}
