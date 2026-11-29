//! Changed areas of a window waiting for its next frame.

use crate::geometry::Rect;

/// Merge two rectangles when their bounding box wastes at most this share of extra pixels.
const MERGE_SLACK_PERCENT: i64 = 25;

#[derive(Debug, Default, Clone)]
pub(crate) struct Damage {
    rects: Vec<Rect>,
    limit: usize,
}

impl Damage {
    /// Holds at most `limit` rectangles; beyond that they collapse into their bounding box.
    pub fn new(limit: usize) -> Self {
        Self {
            rects: Vec::new(),
            limit: limit.max(1),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    #[cfg(test)]
    pub fn rects(&self) -> &[Rect] {
        &self.rects
    }

    pub fn add(&mut self, rect: Rect) {
        if rect.is_empty() {
            return;
        }
        let mut rect = rect;
        // Absorb every rectangle the new one covers or merges cheaply with, repeating
        // because a grown rectangle may now reach others.
        loop {
            let before = self.rects.len();
            if self.rects.iter().any(|existing| existing.contains(&rect)) {
                return;
            }
            self.rects.retain(|existing| {
                if rect.contains(existing) || is_cheap_merge(&rect, existing) {
                    rect = rect.bounds(existing);
                    false
                } else {
                    true
                }
            });
            if self.rects.len() == before {
                break;
            }
        }
        self.rects.push(rect);
        if self.rects.len() > self.limit {
            let bounds = self
                .rects
                .iter()
                .fold(Rect::default(), |bounds, rect| bounds.bounds(rect));
            self.rects.clear();
            self.rects.push(bounds);
        }
    }

    /// Keeps only what lies inside `bounds`.
    pub fn clip(&mut self, bounds: &Rect) {
        let rects = std::mem::take(&mut self.rects);
        for rect in rects {
            if let Some(inside) = rect.intersect(bounds) {
                self.add(inside);
            }
        }
    }

    pub fn take(&mut self) -> Vec<Rect> {
        std::mem::take(&mut self.rects)
    }

    pub fn clear(&mut self) {
        self.rects.clear();
    }
}

fn is_cheap_merge(a: &Rect, b: &Rect) -> bool {
    let merged = a.bounds(b).area();
    let separate = a.area() + b.area();
    merged * 100 <= separate * (100 + MERGE_SLACK_PERCENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_rectangles_inside_others() {
        let mut damage = Damage::new(8);
        damage.add(Rect::new(0, 0, 100, 100));
        damage.add(Rect::new(10, 10, 5, 5));
        assert_eq!(damage.rects(), &[Rect::new(0, 0, 100, 100)]);
    }

    #[test]
    fn merges_neighbours_that_waste_little() {
        let mut damage = Damage::new(8);
        damage.add(Rect::new(0, 0, 10, 10));
        damage.add(Rect::new(10, 0, 10, 10));
        assert_eq!(damage.rects(), &[Rect::new(0, 0, 20, 10)]);
    }

    #[test]
    fn keeps_distant_rectangles_apart() {
        let mut damage = Damage::new(8);
        damage.add(Rect::new(0, 0, 10, 10));
        damage.add(Rect::new(500, 500, 10, 10));
        assert_eq!(damage.rects().len(), 2);
    }

    #[test]
    fn collapses_into_the_bounding_box_past_the_limit() {
        let mut damage = Damage::new(3);
        for index in 0..4 {
            damage.add(Rect::new(index * 100, index * 100, 5, 5));
        }
        assert_eq!(damage.rects(), &[Rect::new(0, 0, 305, 305)]);
    }

    #[test]
    fn clips_to_bounds() {
        let mut damage = Damage::new(8);
        damage.add(Rect::new(-5, -5, 20, 20));
        damage.add(Rect::new(200, 200, 5, 5));
        damage.clip(&Rect::from_size(100, 100));
        assert_eq!(damage.rects(), &[Rect::new(0, 0, 15, 15)]);
    }

    #[test]
    fn ignores_empty_rectangles() {
        let mut damage = Damage::new(8);
        damage.add(Rect::new(0, 0, 0, 10));
        assert!(damage.is_empty());
    }
}
