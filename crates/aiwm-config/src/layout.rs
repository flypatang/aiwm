//! Pure layout geometry. Given an output area, a window count and the
//! [`Layout`] settings, compute where each window goes. Kept free of any
//! Wayland types so it can be unit-tested without a compositor.

use crate::{Layout, LayoutKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Splits `total` into `n` lengths separated by `gap`, spreading the remainder
/// so the parts plus gaps fill `total` exactly. Returns (offset, length) pairs.
fn split(total: u32, n: u32, gap: u32) -> Vec<(u32, u32)> {
    if n == 0 {
        return Vec::new();
    }
    let usable = total.saturating_sub(gap * (n - 1));
    let (base, extra) = (usable / n, usable % n);
    let mut pos = 0;
    (0..n)
        .map(|i| {
            let len = base + u32::from(i < extra);
            let part = (pos, len);
            pos += len + gap;
            part
        })
        .collect()
}

/// Returns one rectangle per window, in stacking order (main windows first),
/// or `None` for the floating layout, where windows keep their own geometry.
pub fn arrange(area: Rect, count: usize, layout: &Layout) -> Option<Vec<Rect>> {
    let n = count as u32;
    let g = layout.gaps;
    // Outer gap around the whole area.
    let inner = Rect {
        x: area.x + g as i32,
        y: area.y + g as i32,
        width: area.width.saturating_sub(2 * g),
        height: area.height.saturating_sub(2 * g),
    };
    match layout.kind {
        LayoutKind::Floating => None,
        LayoutKind::Monocle => Some(vec![inner; count]),
        LayoutKind::Tile => {
            let main = n.min(layout.main_count.max(1));
            let stack = n - main;
            let column = |x: i32, width: u32, k: u32| {
                split(inner.height, k, g).into_iter().map(move |(off, h)| Rect {
                    x,
                    y: inner.y + off as i32,
                    width,
                    height: h,
                })
            };
            if stack == 0 {
                return Some(column(inner.x, inner.width, main).collect());
            }
            let usable = inner.width.saturating_sub(g);
            let main_w = (usable as f32 * layout.main_ratio).round() as u32;
            let stack_w = usable - main_w;
            let stack_x = inner.x + (main_w + g) as i32;
            Some(column(inner.x, main_w, main).chain(column(stack_x, stack_w, stack)).collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect { x: 0, y: 0, width: 1000, height: 600 };

    fn layout(kind: LayoutKind) -> Layout {
        Layout { kind, main_ratio: 0.5, main_count: 1, gaps: 10 }
    }

    #[test]
    fn single_window_fills_area_minus_gaps() {
        let r = arrange(AREA, 1, &layout(LayoutKind::Tile)).unwrap();
        assert_eq!(r, vec![Rect { x: 10, y: 10, width: 980, height: 580 }]);
    }

    #[test]
    fn tile_splits_main_and_stack() {
        let r = arrange(AREA, 3, &layout(LayoutKind::Tile)).unwrap();
        // usable width 970 -> main 485, stack 485 at x = 10 + 485 + 10.
        assert_eq!(r[0], Rect { x: 10, y: 10, width: 485, height: 580 });
        assert_eq!(r[1], Rect { x: 505, y: 10, width: 485, height: 285 });
        assert_eq!(r[2], Rect { x: 505, y: 305, width: 485, height: 285 });
    }

    #[test]
    fn remainder_is_distributed() {
        let parts = split(100, 3, 0);
        assert_eq!(parts, vec![(0, 34), (34, 33), (67, 33)]);
    }

    #[test]
    fn monocle_and_floating() {
        assert_eq!(arrange(AREA, 2, &layout(LayoutKind::Monocle)).unwrap().len(), 2);
        assert!(arrange(AREA, 2, &layout(LayoutKind::Floating)).is_none());
        assert!(arrange(AREA, 0, &layout(LayoutKind::Tile)).unwrap().is_empty());
    }
}
