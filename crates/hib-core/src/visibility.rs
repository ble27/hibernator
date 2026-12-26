//! How much of each window is uncovered, and whether an app counts as visible.
//!
//! Windows are given front to back. Fully transparent windows are ignored.
//! Visible means more than 5% of any remaining window is uncovered.

use crate::limits::{CHROME_BUNDLE_ID, CHROME_WEB_APP_PREFIX, VISIBLE_UNCOVERED_FRACTION};

/// Axis-aligned rectangle in the same coordinate space as the other windows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    /// Area of this rectangle. Zero when width or height is not positive.
    pub fn area(self) -> f64 {
        if self.width <= 0.0 || self.height <= 0.0 {
            0.0
        } else {
            self.width * self.height
        }
    }

    fn right(self) -> f64 {
        self.x + self.width
    }

    fn bottom(self) -> f64 {
        self.y + self.height
    }

    fn intersection(self, other: Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        let width = right - x;
        let height = bottom - y;
        if width > 0.0 && height > 0.0 {
            Some(Self {
                x,
                y,
                width,
                height,
            })
        } else {
            None
        }
    }
}

/// One on-screen window, without a title.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowGeom {
    pub owner: String,
    pub bounds: Rect,
    pub alpha: f64,
    /// False when the window is listed in front but does not hide windows behind it.
    pub covers: bool,
}

/// Map a Chrome web app bundle ID to Chrome. Other IDs stay unchanged.
pub fn canonical_bundle_id(id: &str) -> &str {
    if id.starts_with(CHROME_WEB_APP_PREFIX) {
        CHROME_BUNDLE_ID
    } else {
        id
    }
}

/// True when `fraction` is over the visibility threshold.
pub fn window_is_visible(fraction: f64) -> bool {
    fraction > VISIBLE_UNCOVERED_FRACTION
}

/// Fraction of `window` that is not covered by `covering` rectangles.
pub fn uncovered_fraction(window: Rect, covering: &[Rect]) -> f64 {
    let total = window.area();
    if total == 0.0 {
        return 0.0;
    }
    let mut remaining = vec![window];
    for cover in covering {
        remaining = remaining
            .into_iter()
            .flat_map(|part| subtract(part, *cover))
            .collect();
        if remaining.is_empty() {
            return 0.0;
        }
    }
    let uncovered: f64 = remaining.iter().map(|part| part.area()).sum();
    (uncovered / total).clamp(0.0, 1.0)
}

/// Uncovered fraction of each window. `windows` is front to back.
/// Fully transparent windows neither count nor cover.
/// A window with `covers` false is listed but does not hide windows behind it.
pub fn uncovered_fractions(windows: &[WindowGeom]) -> Vec<f64> {
    windows
        .iter()
        .enumerate()
        .map(|(index, window)| {
            if window.alpha <= 0.0 || window.bounds.area() == 0.0 {
                return 0.0;
            }
            let covering: Vec<Rect> = windows[..index]
                .iter()
                .filter(|front| front.covers && front.alpha > 0.0 && front.bounds.area() > 0.0)
                .map(|front| front.bounds)
                .collect();
            uncovered_fraction(window.bounds, &covering)
        })
        .collect()
}

/// True when any window owned by `app` is visible. Chrome web apps count as Chrome.
/// While the screen is locked, nothing counts as visible.
/// A missing window list is handled by the caller: treat the app as visible.
pub fn app_is_visible(app: &str, windows: &[WindowGeom], screen_locked: bool) -> bool {
    if screen_locked {
        return false;
    }
    let fractions = uncovered_fractions(windows);
    windows.iter().zip(fractions).any(|(window, fraction)| {
        canonical_bundle_id(&window.owner) == canonical_bundle_id(app)
            && window_is_visible(fraction)
    })
}

fn subtract(rect: Rect, cover: Rect) -> Vec<Rect> {
    let Some(hit) = rect.intersection(cover) else {
        return vec![rect];
    };
    let mut parts = Vec::new();
    if hit.y > rect.y {
        parts.push(Rect {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: hit.y - rect.y,
        });
    }
    if hit.bottom() < rect.bottom() {
        parts.push(Rect {
            x: rect.x,
            y: hit.bottom(),
            width: rect.width,
            height: rect.bottom() - hit.bottom(),
        });
    }
    if hit.x > rect.x {
        parts.push(Rect {
            x: rect.x,
            y: hit.y,
            width: hit.x - rect.x,
            height: hit.height,
        });
    }
    if hit.right() < rect.right() {
        parts.push(Rect {
            x: hit.right(),
            y: hit.y,
            width: rect.right() - hit.right(),
            height: hit.height,
        });
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn window(owner: &str, bounds: Rect) -> WindowGeom {
        WindowGeom {
            owner: owner.into(),
            bounds,
            alpha: 1.0,
            covers: true,
        }
    }

    #[test]
    fn visibility_no_overlap_is_fully_uncovered() {
        let window = rect(0.0, 0.0, 100.0, 100.0);
        let other = rect(200.0, 0.0, 100.0, 100.0);
        assert_eq!(uncovered_fraction(window, &[other]), 1.0);
        assert!(window_is_visible(1.0));
    }

    #[test]
    fn visibility_full_cover_is_zero() {
        let window = rect(0.0, 0.0, 100.0, 100.0);
        let cover = rect(0.0, 0.0, 100.0, 100.0);
        assert_eq!(uncovered_fraction(window, &[cover]), 0.0);
        assert!(!window_is_visible(0.0));
    }

    #[test]
    fn visibility_four_percent_sliver_is_not_visible() {
        let window = rect(0.0, 0.0, 100.0, 100.0);
        // Cover 96% from the left, leaving a 4% strip.
        let cover = rect(0.0, 0.0, 96.0, 100.0);
        let fraction = uncovered_fraction(window, &[cover]);
        assert!((fraction - 0.04).abs() < 1e-12, "fraction {fraction}");
        assert!(!window_is_visible(fraction));
    }

    #[test]
    fn visibility_six_percent_sliver_is_visible() {
        let window = rect(0.0, 0.0, 100.0, 100.0);
        let cover = rect(0.0, 0.0, 94.0, 100.0);
        let fraction = uncovered_fraction(window, &[cover]);
        assert!((fraction - 0.06).abs() < 1e-12, "fraction {fraction}");
        assert!(window_is_visible(fraction));
    }

    #[test]
    fn visibility_exactly_five_percent_is_not_over_the_threshold() {
        assert!(!window_is_visible(0.05));
        assert!(window_is_visible(0.050_000_1));
    }

    #[test]
    fn visibility_two_displays_do_not_cover_each_other() {
        let left = window("chrome", rect(0.0, 0.0, 100.0, 100.0));
        let right = window("vscode", rect(2000.0, 0.0, 100.0, 100.0));
        let fractions = uncovered_fractions(&[left.clone(), right.clone()]);
        assert_eq!(fractions, vec![1.0, 1.0]);
        assert!(app_is_visible(
            "chrome",
            &[left.clone(), right.clone()],
            false
        ));
        assert!(app_is_visible("vscode", &[left, right], false));
    }

    #[test]
    fn visibility_several_windows_can_cover_one_together() {
        let back = window("chrome", rect(0.0, 0.0, 100.0, 100.0));
        let left = window("vscode", rect(0.0, 0.0, 50.0, 100.0));
        let right = window("safari", rect(50.0, 0.0, 50.0, 100.0));
        // Front to back: left, right, then chrome.
        let windows = [left, right, back];
        let fractions = uncovered_fractions(&windows);
        assert_eq!(fractions[2], 0.0);
        assert!(!app_is_visible("chrome", &windows, false));
        assert!(app_is_visible("vscode", &windows, false));
    }

    #[test]
    fn visibility_ignores_fully_transparent_windows() {
        let cover = WindowGeom {
            owner: "vscode".into(),
            bounds: rect(0.0, 0.0, 100.0, 100.0),
            alpha: 0.0,
            covers: true,
        };
        let back = window("chrome", rect(0.0, 0.0, 100.0, 100.0));
        let windows = [cover, back];
        assert!(app_is_visible("chrome", &windows, false));
        assert!(!app_is_visible("vscode", &windows, false));
    }

    #[test]
    fn visibility_locked_screen_counts_nothing_as_visible() {
        let windows = [window("chrome", rect(0.0, 0.0, 100.0, 100.0))];
        assert!(!app_is_visible("chrome", &windows, true));
    }

    #[test]
    fn visibility_chrome_web_app_counts_as_chrome() {
        assert_eq!(
            canonical_bundle_id("com.google.Chrome.app.example"),
            CHROME_BUNDLE_ID
        );
        let windows = [window(
            "com.google.Chrome.app.example",
            rect(0.0, 0.0, 80.0, 80.0),
        )];
        assert!(app_is_visible("com.google.Chrome", &windows, false));
        assert!(app_is_visible(
            "com.google.Chrome.app.example",
            &windows,
            false
        ));
    }

    #[test]
    fn visibility_non_covering_front_window_does_not_hide() {
        let overlay = WindowGeom {
            owner: "overlay".into(),
            bounds: rect(0.0, 0.0, 100.0, 100.0),
            alpha: 1.0,
            covers: false,
        };
        let back = window("chrome", rect(10.0, 10.0, 80.0, 80.0));
        let windows = [overlay, back];
        assert!(app_is_visible("chrome", &windows, false));
    }
}
