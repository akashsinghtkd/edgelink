//! Screen arrangement geometry, in "layout units" = macOS points.
//!
//! The Mac's displays sit where macOS puts them (global display coordinates).
//! Each device is a rectangle of its size in logical pixels (pixels / scaling),
//! placed so it touches a Mac display edge. The pointer crosses only where the
//! rectangles actually share an edge.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl LRect {
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
    /// Half-open containment: [x, right) x [y, bottom).
    pub fn contains(&self, px: f64, py: f64) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }
    /// True if the interiors overlap (touching edges do not count).
    pub fn overlaps(&self, o: &LRect) -> bool {
        self.x < o.right() - 0.5 && o.x < self.right() - 0.5 && self.y < o.bottom() - 0.5 && o.y < self.bottom() - 0.5
    }
    pub fn at(&self, x: f64, y: f64) -> LRect {
        LRect { x, y, ..*self }
    }
}

/// Where two rectangles touch: the shared segment's endpoints, if any.
pub fn shared_edge(a: &LRect, b: &LRect) -> Option<((f64, f64), (f64, f64))> {
    const T: f64 = 1.0;
    let vert = |x: f64| {
        let (y0, y1) = (a.y.max(b.y), a.bottom().min(b.bottom()));
        (y1 - y0 > T).then_some(((x, y0), (x, y1)))
    };
    let horiz = |y: f64| {
        let (x0, x1) = (a.x.max(b.x), a.right().min(b.right()));
        (x1 - x0 > T).then_some(((x0, y), (x1, y)))
    };
    if (a.right() - b.x).abs() < T {
        return vert(a.right());
    }
    if (b.right() - a.x).abs() < T {
        return vert(a.x);
    }
    if (a.bottom() - b.y).abs() < T {
        return horiz(a.bottom());
    }
    if (b.bottom() - a.y).abs() < T {
        return horiz(a.y);
    }
    None
}

/// Default spot for a device that has never been arranged.
#[allow(dead_code)] // used by tests; new devices get a spot via `legacy_position`
pub fn default_position(size: (f64, f64), macs: &[LRect], others: &[LRect]) -> LRect {
    let main = macs.first().copied().unwrap_or(LRect { x: 0.0, y: 0.0, w: 1440.0, h: 900.0 });
    let right_most = macs.iter().fold(main, |a, m| if m.right() > a.right() { *m } else { a });
    let r = LRect { x: right_most.right(), y: right_most.y, w: size.0, h: size.1 };
    snap(r, macs, others)
}

/// Move `r` to the nearest valid place touching a Mac display: no overlaps,
/// at least some shared edge, with gentle alignment to display edges/centres.
pub fn snap(r: LRect, macs: &[LRect], others: &[LRect]) -> LRect {
    let mut best: Option<(f64, LRect)> = None;
    for m in macs {
        let min_y = (r.h.min(m.h) * 0.15).min(120.0);
        let min_x = (r.w.min(m.w) * 0.15).min(120.0);
        let y_range = (m.y - r.h + min_y, m.bottom() - min_y);
        let x_range = (m.x - r.w + min_x, m.right() - min_x);
        let align_y = |y: f64| align(y, r.h, m.y, m.h);
        let align_x = |x: f64| align(x, r.w, m.x, m.w);
        let candidates = [
            r.at(m.right(), align_y(r.y.clamp(y_range.0, y_range.1))),
            r.at(m.x - r.w, align_y(r.y.clamp(y_range.0, y_range.1))),
            r.at(align_x(r.x.clamp(x_range.0, x_range.1)), m.y - r.h),
            r.at(align_x(r.x.clamp(x_range.0, x_range.1)), m.bottom()),
        ];
        for c in candidates {
            if macs.iter().chain(others.iter()).any(|o| c.overlaps(o)) {
                continue;
            }
            let d = (c.x - r.x).hypot(c.y - r.y);
            if best.map(|(bd, _)| d < bd).unwrap_or(true) {
                best = Some((d, c));
            }
        }
    }
    best.map(|(_, c)| c).unwrap_or(r)
}

/// Snap a start coordinate to line up starts, ends or centres when close.
fn align(v: f64, len: f64, m_v: f64, m_len: f64) -> f64 {
    const PULL: f64 = 40.0;
    for target in [m_v, m_v + m_len - len, m_v + (m_len - len) / 2.0] {
        if (v - target).abs() < PULL {
            return target;
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mac() -> Vec<LRect> {
        vec![LRect { x: 0.0, y: 0.0, w: 1470.0, h: 956.0 }]
    }

    #[test]
    fn default_goes_right_and_shares_an_edge() {
        let r = default_position((1920.0, 1080.0), &mac(), &[]);
        assert_eq!((r.x, r.y), (1470.0, 0.0));
        let e = shared_edge(&mac()[0], &r).unwrap();
        assert_eq!(e, ((1470.0, 0.0), (1470.0, 956.0)));
    }

    #[test]
    fn drop_below_snaps_below() {
        let r = LRect { x: 300.0, y: 1100.0, w: 1920.0, h: 1080.0 };
        let s = snap(r, &mac(), &[]);
        assert_eq!(s.y, 956.0);
        assert!(shared_edge(&mac()[0], &s).is_some());
    }

    #[test]
    fn dropping_on_top_of_the_mac_moves_it_out() {
        let r = LRect { x: 1000.0, y: 100.0, w: 800.0, h: 600.0 };
        let s = snap(r, &mac(), &[]);
        assert!(!s.overlaps(&mac()[0]));
        assert!(shared_edge(&mac()[0], &s).is_some());
    }

    #[test]
    fn partial_edge_keeps_offset() {
        // Device to the right, dropped 500 points lower: edge shared only partly.
        let r = LRect { x: 1500.0, y: 500.0, w: 1920.0, h: 1080.0 };
        let s = snap(r, &mac(), &[]);
        assert_eq!((s.x, s.y), (1470.0, 500.0));
        assert_eq!(shared_edge(&mac()[0], &s).unwrap(), ((1470.0, 500.0), (1470.0, 956.0)));
    }

    #[test]
    fn devices_do_not_overlap_each_other() {
        let first = LRect { x: 1470.0, y: 0.0, w: 1920.0, h: 1080.0 };
        let r = LRect { x: 1480.0, y: 10.0, w: 1280.0, h: 800.0 };
        let s = snap(r, &mac(), &[first]);
        assert!(!s.overlaps(&first));
        assert!(!s.overlaps(&mac()[0]));
    }

    #[test]
    fn close_edges_align() {
        let r = LRect { x: 1470.0, y: 25.0, w: 1920.0, h: 1080.0 };
        assert_eq!(snap(r, &mac(), &[]).y, 0.0);
    }
}
