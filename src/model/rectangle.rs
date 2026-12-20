//! Integer rectangle bounds, ported from `org.openpnp.model.Rectangle`.

/// An integer rectangle with a top-left origin and width/height extents.
///
/// The Java class is a simple XML data holder. Rust adds basic half-open
/// containment and intersection helpers for image and board bounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rectangle {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rectangle {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Half-open right edge (`x + width`).
    pub const fn right(self) -> i32 {
        self.x.saturating_add(self.width)
    }

    /// Half-open bottom edge (`y + height`).
    pub const fn bottom(self) -> i32 {
        self.y.saturating_add(self.height)
    }

    pub const fn is_empty(self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    /// Check a pixel coordinate using half-open bounds.
    pub const fn contains(self, x: i32, y: i32) -> bool {
        !self.is_empty() && x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }

    /// Intersection of two rectangles, or `None` when they do not overlap.
    pub fn intersection(self, other: Self) -> Option<Self> {
        if self.is_empty() || other.is_empty() {
            return None;
        }
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        (right > x && bottom > y).then(|| Self::new(x, y, right - x, bottom - y))
    }

    /// Smallest rectangle containing both inputs. Empty inputs are ignored.
    pub fn union(self, other: Self) -> Self {
        match (self.is_empty(), other.is_empty()) {
            (true, true) => Self::default(),
            (true, false) => other,
            (false, true) => self,
            (false, false) => {
                let x = self.x.min(other.x);
                let y = self.y.min(other.y);
                let right = self.right().max(other.right());
                let bottom = self.bottom().max(other.bottom());
                Self::new(x, y, right - x, bottom - y)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Rectangle;

    #[test]
    fn bounds_use_half_open_edges() {
        let rectangle = Rectangle::new(10, 20, 30, 40);
        assert_eq!(rectangle.right(), 40);
        assert_eq!(rectangle.bottom(), 60);
        assert!(rectangle.contains(10, 20));
        assert!(rectangle.contains(39, 59));
        assert!(!rectangle.contains(40, 59));
        assert!(!rectangle.contains(39, 60));
        assert!(!rectangle.contains(9, 20));
        assert!(!rectangle.contains(10, 19));
        assert!(!rectangle.contains(i32::MAX, i32::MAX));
    }

    #[test]
    fn empty_and_union_and_intersection_handle_touching_edges() {
        let a = Rectangle::new(0, 0, 10, 10);
        let b = Rectangle::new(5, 5, 10, 10);
        assert_eq!(a.intersection(b), Some(Rectangle::new(5, 5, 5, 5)));
        assert_eq!(
            a.intersection(Rectangle::new(10, 0, 5, 5)),
            None,
            "touching edges do not overlap in half-open bounds"
        );
        assert_eq!(a.union(b), Rectangle::new(0, 0, 15, 15));
        let empty = Rectangle::new(4, 4, 0, 10);
        assert!(empty.is_empty());
        assert_eq!(empty.intersection(a), None);
        assert_eq!(empty.union(a), a);
        assert_eq!(a.union(empty), a);
        assert_eq!(empty.union(Rectangle::default()), Rectangle::default());
    }
}
