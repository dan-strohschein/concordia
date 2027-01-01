//! The surface cache's atlas (M9 9.3a, ADR-0202): a square of power-of-two side shared by every
//! card, allocated as a quadtree (a card gets the smallest power-of-two square holding it, the
//! first free one in a fixed order, so allocation is deterministic; freed squares merge back), and
//! the per-frame capture budget.

use crate::PhotonError;

/// A square of the atlas, in texels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    /// Left.
    pub x: u32,
    /// Top.
    pub y: u32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

impl Rect {
    /// Whether the two share a texel.
    pub fn overlaps(&self, other: &Rect) -> bool {
        self.x < other.x + other.width
            && other.x < self.x + self.width
            && self.y < other.y + other.height
            && other.y < self.y + self.height
    }
}

/// A node of the quadtree.
#[derive(Debug, Clone)]
enum Node {
    Free,
    Used,
    Split(Box<[Node; 4]>),
}

/// The atlas.
#[derive(Debug, Clone)]
pub struct Atlas {
    size: u32,
    root: Node,
    used: u64,
    /// The smallest side that found no space since space was last freed: nothing as large will
    /// (M7 7.0d: a full atlas isn't searched again for each card left out).
    full_from: u32,
}

impl Atlas {
    /// An empty atlas `size` texels square (a power of two).
    pub fn new(size: u32) -> Result<Self, PhotonError> {
        if !size.is_power_of_two() {
            return Err(PhotonError::invalid(
                "atlas size",
                format!("{size} is not a power of two"),
            ));
        }
        Ok(Self {
            size,
            root: Node::Free,
            used: 0,
            full_from: u32::MAX,
        })
    }

    /// A square holding `width` × `height` texels, or `None` when nothing that size is free.
    pub fn alloc(&mut self, width: u32, height: u32) -> Option<Rect> {
        if width == 0 || height == 0 || width.max(height) > self.size {
            return None;
        }
        let side = width.max(height).next_power_of_two();
        if side >= self.full_from {
            return None;
        }
        let Some((x, y)) = place(&mut self.root, (0, 0, self.size), side) else {
            self.full_from = side;
            return None;
        };
        self.used += u64::from(side) * u64::from(side);
        Some(Rect {
            x,
            y,
            width: side,
            height: side,
        })
    }

    /// Whether no square `side` texels across, or larger, can be free (M7 7.0d: one question for
    /// all of an instance's cards). `false` when it isn't known.
    pub fn is_full_for(&self, side: u32) -> bool {
        side.next_power_of_two() >= self.full_from
    }

    /// Returns `rect` (from [`Atlas::alloc`]); free siblings merge back into their parent.
    pub fn free(&mut self, rect: Rect) {
        if release(&mut self.root, (0, 0, self.size), rect) {
            self.used -= u64::from(rect.width) * u64::from(rect.height);
            self.full_from = u32::MAX;
        }
    }

    /// Texels allocated.
    pub fn used_texels(&self) -> u64 {
        self.used
    }

    /// Side in texels.
    pub fn size(&self) -> u32 {
        self.size
    }
}

/// The four quarters of square (x, y, size): top-left, top-right, bottom-left, bottom-right.
fn quarters((x, y, size): (u32, u32, u32)) -> [(u32, u32, u32); 4] {
    let h = size / 2;
    [(x, y, h), (x + h, y, h), (x, y + h, h), (x + h, y + h, h)]
}

/// Places a `side` square in `node` (covering `at`), splitting free squares that are larger.
fn place(node: &mut Node, at: (u32, u32, u32), side: u32) -> Option<(u32, u32)> {
    let size = at.2;
    if size < side {
        return None;
    }
    match node {
        Node::Used => None,
        Node::Free if size == side => {
            *node = Node::Used;
            Some((at.0, at.1))
        }
        Node::Free => {
            *node = Node::Split(Box::new([Node::Free, Node::Free, Node::Free, Node::Free]));
            place(node, at, side)
        }
        Node::Split(children) => {
            if size == side {
                return None;
            }
            let quarters = quarters(at);
            children
                .iter_mut()
                .zip(quarters)
                .find_map(|(child, q)| place(child, q, side))
        }
    }
}

/// Frees `rect` under `node`; true if it was allocated there.
fn release(node: &mut Node, at: (u32, u32, u32), rect: Rect) -> bool {
    let (x, y, size) = at;
    match node {
        Node::Used if (x, y, size) == (rect.x, rect.y, rect.width) && rect.width == rect.height => {
            *node = Node::Free;
            true
        }
        Node::Split(children) => {
            let freed = children
                .iter_mut()
                .zip(quarters(at))
                .any(|(child, q)| contains(q, rect) && release(child, q, rect));
            if children.iter().all(|c| matches!(c, Node::Free)) {
                *node = Node::Free;
            }
            freed
        }
        _ => false,
    }
}

fn contains((x, y, size): (u32, u32, u32), r: Rect) -> bool {
    r.x >= x && r.y >= y && r.x + r.width <= x + size && r.y + r.height <= y + size
}

/// A card waiting to be captured this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CaptureRequest {
    /// The card.
    pub card: u32,
    /// Texels its capture writes.
    pub texels: u64,
    /// How large it is on screen (pixels across): larger first.
    pub screen: f32,
}

/// The cards captured this frame within `budget` texels: largest on screen first (ties by card),
/// smaller ones filling what's left. The first is captured even over the budget, so a card larger
/// than the budget isn't starved; no budget captures nothing.
pub fn schedule(requests: &[CaptureRequest], budget: u64) -> Vec<u32> {
    if budget == 0 {
        return Vec::new();
    }
    let mut order: Vec<&CaptureRequest> = requests.iter().collect();
    order.sort_by(|a, b| b.screen.total_cmp(&a.screen).then(a.card.cmp(&b.card)));
    let mut spent = 0u64;
    let mut picked = Vec::new();
    for r in order {
        if picked.is_empty() || spent + r.texels <= budget {
            spent += r.texels;
            picked.push(r.card);
        }
    }
    picked
}
