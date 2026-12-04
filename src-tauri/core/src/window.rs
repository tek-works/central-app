//! Remembering where the window was, and refusing to restore it off-screen.
//! All values are physical pixels.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// A monitor's area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Geometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub width: u32,
    pub height: u32,
    /// The saved spot, or centred if that is on no monitor. `None` when the
    /// monitors are unknown: leave the window where it is.
    pub position: Option<(i32, i32)>,
    pub maximized: bool,
}

/// Smaller than this is a damaged file, not a window.
const MIN_SANE: u32 = 200;
/// The strip along the top the user drags the window by.
const TITLE: i64 = 40;
/// How much of it must be on a monitor to count as reachable.
const NEED_WIDTH: i64 = 120;
const NEED_HEIGHT: i64 = 20;

fn overlap(a_start: i64, a_len: i64, b_start: i64, b_len: i64) -> i64 {
    ((a_start + a_len).min(b_start + b_len) - a_start.max(b_start)).max(0)
}

pub fn place(saved: Geometry, monitors: &[Rect]) -> Option<Placement> {
    if saved.width < MIN_SANE || saved.height < MIN_SANE {
        return None;
    }

    let home = monitors.iter().find(|m| {
        let across = overlap(
            saved.x.into(),
            saved.width.into(),
            m.x.into(),
            m.width.into(),
        );
        let down = overlap(saved.y.into(), TITLE, m.y.into(), m.height.into());

        across >= NEED_WIDTH && down >= NEED_HEIGHT
    });

    // Never larger than the monitor it lands on (or the biggest one).
    let bound = home
        .or_else(|| {
            monitors
                .iter()
                .max_by_key(|m| u64::from(m.width) * u64::from(m.height))
        })
        .copied();

    let width = bound.map_or(saved.width, |m| saved.width.min(m.width));
    let height = bound.map_or(saved.height, |m| saved.height.min(m.height));

    // Centred by arithmetic: a toolkit asked to centre a window it has not
    // shown yet does not know its size.
    let position = match home {
        Some(_) => Some((saved.x, saved.y)),
        None => bound.map(|m| {
            let middle = |start: i32, outer: u32, inner: u32| {
                start.saturating_add(i32::try_from((outer - inner) / 2).unwrap_or(0))
            };

            (middle(m.x, m.width, width), middle(m.y, m.height, height))
        }),
    };

    Some(Placement {
        width,
        height,
        position,
        maximized: saved.maximized,
    })
}

/// Fold the window's current state into what is remembered. While maximised the
/// normal bounds are kept, so unmaximising after a restart returns to them.
pub fn observe(previous: Option<Geometry>, current: Geometry) -> Geometry {
    match previous {
        Some(p) if current.maximized => Geometry {
            maximized: true,
            ..p
        },
        _ => current,
    }
}

pub fn load(path: &Path) -> Option<Geometry> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

pub fn save(path: &Path, geometry: Geometry) -> std::io::Result<()> {
    crate::fsx::write_private(path, &serde_json::to_vec(&geometry)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };

    fn at(x: i32, y: i32) -> Geometry {
        Geometry {
            x,
            y,
            width: 1100,
            height: 720,
            maximized: false,
        }
    }

    #[test]
    fn a_visible_window_returns_where_it_was() {
        assert_eq!(
            place(at(100, 80), &[SCREEN]).unwrap().position,
            Some((100, 80))
        );

        let left = Rect { x: -1920, ..SCREEN };
        assert_eq!(
            place(at(-1500, 10), &[SCREEN, left]).unwrap().position,
            Some((-1500, 10))
        );
    }

    #[test]
    fn an_unreachable_window_is_centred() {
        for g in [
            at(3000, 100),      // monitor unplugged
            at(100, -300),      // title bar above the screen
            at(1880, 100),      // a sliver at the edge
            at(100, 1075),      // title bar below the screen
            at(-32000, -32000), // Windows' minimised position
        ] {
            let position = place(g, &[SCREEN]).unwrap().position;
            assert_eq!(position, Some((410, 180)), "{g:?}");
        }

        assert_eq!(place(at(0, 0), &[]).unwrap().position, None);
    }

    #[test]
    fn size_is_bounded_and_damage_ignored() {
        let huge = Geometry {
            width: 5000,
            height: 4000,
            ..at(0, 0)
        };
        let p = place(huge, &[SCREEN]).unwrap();
        assert_eq!((p.width, p.height), (1920, 1080));

        let tiny = Geometry {
            width: 10,
            ..at(0, 0)
        };
        assert_eq!(place(tiny, &[SCREEN]), None);
    }

    #[test]
    fn maximising_keeps_the_normal_bounds() {
        let normal = at(50, 60);
        let max = Geometry {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            maximized: true,
        };

        let kept = observe(Some(normal), max);
        assert!(kept.maximized);
        assert_eq!((kept.x, kept.width), (50, 1100));
        assert_eq!(observe(Some(kept), normal), normal);
    }
}
