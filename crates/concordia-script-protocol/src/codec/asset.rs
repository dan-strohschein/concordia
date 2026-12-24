//! Asset commands in the native run envelope (M21 21.9): command tag 6, then the record flag,
//! the op's tag and its fields. Float streams are a count then little-endian bits.

use concordia_core::transient::TransientId;

use super::{Reader, Writer, invalid};
use crate::ProtocolError;
use concordia_core::id::EntityId;

use crate::asset::{
    AssetCommand, AssetOp, InstanceData, InstanceEdit, MeshArrays, MeshPatch, Param, ParamValue,
    PixelFormat, TextureImage, TexturePatch,
};

impl Writer {
    pub(super) fn asset(&mut self, a: &AssetCommand) {
        self.u8(u8::from(a.record));
        match &a.op {
            AssetOp::CreateMesh(m) => {
                self.u8(0);
                self.mesh(m);
            }
            AssetOp::ReplaceMesh(id, m) => {
                self.u8(1);
                self.id(*id);
                self.mesh(m);
            }
            AssetOp::PatchMesh(id, p) => {
                self.u8(2);
                self.id(*id);
                self.patch(p);
            }
            AssetOp::CreateMaterial { parent, params } => {
                self.u8(3);
                self.str(parent);
                self.params(params);
            }
            AssetOp::SetParams(id, params) => {
                self.u8(4);
                self.id(*id);
                self.params(params);
            }
            AssetOp::CreateTexture(t) => {
                self.u8(5);
                self.u32(t.width);
                self.u32(t.height);
                self.u8(format_tag(t.format));
                self.bytes(&t.bytes);
            }
            AssetOp::CreateTextureArray(layers) => {
                self.u8(9);
                self.u32(layers.len() as u32);
                for t in layers {
                    self.u32(t.width);
                    self.u32(t.height);
                    self.u8(format_tag(t.format));
                    self.bytes(&t.bytes);
                }
            }
            AssetOp::CreateEffect(text) => {
                self.u8(11);
                self.str(text);
            }
            AssetOp::PatchTexture(id, p) => {
                self.u8(6);
                self.id(*id);
                for v in [p.x, p.y, p.width, p.height] {
                    self.u32(v);
                }
                self.bytes(&p.bytes);
            }
            AssetOp::Release(id) => {
                self.u8(7);
                self.id(*id);
            }
            AssetOp::DrawMaterial { target, material } => {
                self.u8(10);
                self.id(*target);
                self.str(material);
            }
            AssetOp::StampMaterial {
                target,
                material,
                at,
            } => {
                self.u8(12);
                self.id(*target);
                self.str(material);
                self.u32(at.x as u32);
                self.u32(at.y as u32);
                self.u32(at.width);
                self.u32(at.height);
            }
            AssetOp::Instances { entity, edit } => {
                self.u8(8);
                self.ids(&[*entity]);
                self.instance_edit(edit);
            }
        }
    }

    fn instance_edit(&mut self, edit: &InstanceEdit) {
        match edit {
            InstanceEdit::Add(items) => {
                self.u8(0);
                self.instances(items);
            }
            InstanceEdit::Set { first, instances } => {
                self.u8(1);
                self.u32(*first);
                self.instances(instances);
            }
            InstanceEdit::Remove { first, count } => {
                self.u8(2);
                self.u32(*first);
                self.u32(*count);
            }
            InstanceEdit::Clear => self.u8(3),
            InstanceEdit::Visible(n) => {
                self.u8(4);
                self.u8(u8::from(n.is_some()));
                self.u32(n.unwrap_or(0));
            }
        }
    }

    fn instances(&mut self, items: &[InstanceData]) {
        let rows: Vec<[f32; crate::asset::INSTANCE_FLOATS]> =
            items.iter().map(InstanceData::to_floats).collect();
        self.floats(&rows);
    }

    fn id(&mut self, id: TransientId) {
        self.str(&id.to_string());
    }

    fn floats<const N: usize>(&mut self, items: &[[f32; N]]) {
        self.len(items.len());
        for v in items.as_flattened() {
            self.u32(v.to_bits());
        }
    }

    fn indices(&mut self, items: &[u32]) {
        self.len(items.len());
        items.iter().for_each(|i| self.u32(*i));
    }

    fn mesh(&mut self, m: &MeshArrays) {
        self.floats(&m.positions);
        self.floats(&m.normals);
        self.floats(&m.tangents);
        self.floats(&m.uv0);
        self.floats(&m.uv1);
        self.floats(&m.colors);
        self.indices(&m.indices);
        self.floats(&m.custom0);
        self.floats(&m.custom1);
        self.floats(&m.custom2);
        self.floats(&m.custom3);
        let joints: Vec<u32> = m
            .joints
            .as_flattened()
            .iter()
            .map(|&j| u32::from(j))
            .collect();
        self.indices(&joints);
        self.floats(&m.weights);
    }

    fn patch(&mut self, p: &MeshPatch) {
        self.u32(p.first_vertex);
        self.floats(&p.positions);
        self.floats(&p.normals);
        self.floats(&p.tangents);
        self.floats(&p.uv0);
        self.floats(&p.uv1);
        self.floats(&p.colors);
        self.u32(p.first_index);
        self.indices(&p.indices);
    }

    fn params(&mut self, params: &[Param]) {
        self.len(params.len());
        for p in params {
            self.str(&p.name);
            match &p.value {
                ParamValue::Scalar(v) => {
                    self.u8(0);
                    self.u32(v.to_bits());
                }
                ParamValue::Vector(v) => {
                    self.u8(1);
                    self.len(v.len());
                    v.iter().for_each(|x| self.u32(x.to_bits()));
                }
                ParamValue::Texture(t) => {
                    self.u8(2);
                    self.str(t);
                }
                ParamValue::Json(j) => {
                    self.u8(3);
                    self.str(j);
                }
                ParamValue::Clear => self.u8(4),
            }
        }
    }
}

fn format_tag(f: PixelFormat) -> u8 {
    match f {
        PixelFormat::Rgba8Srgb => 0,
        PixelFormat::Rgba8Linear => 1,
        PixelFormat::Rgba16Float => 2,
        PixelFormat::R8 => 3,
    }
}

impl Reader<'_> {
    pub(super) fn asset(&mut self) -> Result<AssetCommand, ProtocolError> {
        let record = match self.u8()? {
            0 => false,
            1 => true,
            b => return Err(invalid(format!("asset record flag {b}"))),
        };
        let op = match self.u8()? {
            0 => AssetOp::CreateMesh(self.mesh()?),
            1 => AssetOp::ReplaceMesh(self.id()?, self.mesh()?),
            2 => AssetOp::PatchMesh(self.id()?, self.patch()?),
            3 => AssetOp::CreateMaterial {
                parent: self.string()?,
                params: self.params()?,
            },
            4 => AssetOp::SetParams(self.id()?, self.params()?),
            5 => AssetOp::CreateTexture(TextureImage {
                width: self.u32()?,
                height: self.u32()?,
                format: self.format()?,
                bytes: self.bytes()?,
            }),
            6 => AssetOp::PatchTexture(
                self.id()?,
                TexturePatch {
                    x: self.u32()?,
                    y: self.u32()?,
                    width: self.u32()?,
                    height: self.u32()?,
                    bytes: self.bytes()?,
                },
            ),
            7 => AssetOp::Release(self.id()?),
            9 => {
                let n = self.u32()?;
                if n > crate::asset::array::MAX_LAYERS {
                    return Err(invalid(format!("{n} texture array layers")));
                }
                let layers = (0..n)
                    .map(|_| {
                        Ok(TextureImage {
                            width: self.u32()?,
                            height: self.u32()?,
                            format: self.format()?,
                            bytes: self.bytes()?,
                        })
                    })
                    .collect::<Result<_, ProtocolError>>()?;
                AssetOp::CreateTextureArray(layers)
            }
            10 => AssetOp::DrawMaterial {
                target: self.id()?,
                material: self.string()?,
            },
            11 => AssetOp::CreateEffect(self.string()?),
            12 => AssetOp::StampMaterial {
                target: self.id()?,
                material: self.string()?,
                at: crate::asset::StampRect {
                    x: self.u32()? as i32,
                    y: self.u32()? as i32,
                    width: self.u32()?,
                    height: self.u32()?,
                },
            },
            8 => AssetOp::Instances {
                entity: self.entity()?,
                edit: self.instance_edit()?,
            },
            tag => return Err(invalid(format!("unknown asset op tag {tag}"))),
        };
        Ok(AssetCommand { op, record })
    }

    fn id(&mut self) -> Result<TransientId, ProtocolError> {
        self.string()?
            .parse()
            .map_err(|e: concordia_core::transient::TransientIdError| invalid(e.to_string()))
    }

    pub(super) fn entity(&mut self) -> Result<EntityId, ProtocolError> {
        let ids = self.ids()?;
        match ids.as_slice() {
            [id] => Ok(*id),
            _ => Err(invalid(format!("{} entity ids, not one", ids.len()))),
        }
    }

    fn instance_edit(&mut self) -> Result<InstanceEdit, ProtocolError> {
        Ok(match self.u8()? {
            0 => InstanceEdit::Add(self.instances()?),
            1 => InstanceEdit::Set {
                first: self.u32()?,
                instances: self.instances()?,
            },
            2 => InstanceEdit::Remove {
                first: self.u32()?,
                count: self.u32()?,
            },
            3 => InstanceEdit::Clear,
            4 => {
                let some = self.u8()? != 0;
                let n = self.u32()?;
                InstanceEdit::Visible(some.then_some(n))
            }
            tag => return Err(invalid(format!("unknown instance edit tag {tag}"))),
        })
    }

    fn instances(&mut self) -> Result<Vec<InstanceData>, ProtocolError> {
        Ok(self
            .floats::<{ crate::asset::INSTANCE_FLOATS }>()?
            .iter()
            .map(InstanceData::from_floats)
            .collect())
    }

    fn format(&mut self) -> Result<PixelFormat, ProtocolError> {
        Ok(match self.u8()? {
            0 => PixelFormat::Rgba8Srgb,
            1 => PixelFormat::Rgba8Linear,
            2 => PixelFormat::Rgba16Float,
            3 => PixelFormat::R8,
            tag => return Err(invalid(format!("unknown pixel format {tag}"))),
        })
    }

    /// A counted float stream; the count is checked against the bytes left.
    fn floats<const N: usize>(&mut self) -> Result<Vec<[f32; N]>, ProtocolError> {
        let n = self.u32()? as usize;
        let bytes = self.take(
            n.checked_mul(N * 4)
                .ok_or_else(|| invalid("overflow".into()))?,
        )?;
        let float = |c: &[u8], i: usize| {
            f32::from_bits(u32::from_le_bytes([c[i], c[i + 1], c[i + 2], c[i + 3]]))
        };
        Ok(bytes
            .chunks_exact(N * 4)
            .map(|c| std::array::from_fn(|i| float(c, 4 * i)))
            .collect())
    }

    fn indices(&mut self) -> Result<Vec<u32>, ProtocolError> {
        let n = self.u32()? as usize;
        let bytes = self.take(n.checked_mul(4).ok_or_else(|| invalid("overflow".into()))?)?;
        Ok(bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_le_bytes(*b))
            .collect())
    }

    fn mesh(&mut self) -> Result<MeshArrays, ProtocolError> {
        Ok(MeshArrays {
            positions: self.floats()?,
            normals: self.floats()?,
            tangents: self.floats()?,
            uv0: self.floats()?,
            uv1: self.floats()?,
            colors: self.floats()?,
            indices: self.indices()?,
            custom0: self.floats()?,
            custom1: self.floats()?,
            custom2: self.floats()?,
            custom3: self.floats()?,
            joints: self.joints()?,
            weights: self.floats()?,
        })
    }

    /// Joint indices: `u32`s in groups of four, each below 65536.
    fn joints(&mut self) -> Result<Vec<[u16; 4]>, ProtocolError> {
        let flat = self
            .indices()?
            .into_iter()
            .map(u16::try_from)
            .collect::<Result<Vec<u16>, _>>()
            .map_err(|_| invalid("a joint index past 65535".into()))?;
        let (items, rest) = flat.as_chunks::<4>();
        match rest.is_empty() {
            true => Ok(items.to_vec()),
            false => Err(invalid("joint indices not in fours".into())),
        }
    }

    fn patch(&mut self) -> Result<MeshPatch, ProtocolError> {
        Ok(MeshPatch {
            first_vertex: self.u32()?,
            positions: self.floats()?,
            normals: self.floats()?,
            tangents: self.floats()?,
            uv0: self.floats()?,
            uv1: self.floats()?,
            colors: self.floats()?,
            first_index: self.u32()?,
            indices: self.indices()?,
        })
    }

    fn params(&mut self) -> Result<Vec<Param>, ProtocolError> {
        self.list(|r| {
            let name = r.string()?;
            let value = match r.u8()? {
                0 => ParamValue::Scalar(f32::from_bits(r.u32()?)),
                1 => {
                    let n = r.u32()? as usize;
                    if n > 4 {
                        return Err(invalid(format!("{n} numbers in a parameter vector")));
                    }
                    ParamValue::Vector(
                        (0..n)
                            .map(|_| r.u32().map(f32::from_bits))
                            .collect::<Result<_, _>>()?,
                    )
                }
                2 => ParamValue::Texture(r.string()?),
                3 => ParamValue::Json(r.string()?),
                4 => ParamValue::Clear,
                tag => return Err(invalid(format!("unknown parameter value tag {tag}"))),
            };
            Ok(Param { name, value })
        })
    }
}
