use crate::config::Direction;

pub type Id = u32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn inset(self, margin: i32) -> Self {
        let margin = margin.min((self.w.min(self.h) - 1).max(0) / 2);
        Self {
            x: self.x + margin,
            y: self.y + margin,
            w: (self.w - 2 * margin).max(1),
            h: (self.h - 2 * margin).max(1),
        }
    }

    pub fn center(self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }

    pub fn contains(self, (x, y): (i32, i32)) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }

    pub fn fit(mut self, bounds: Self) -> Self {
        self.w = self.w.clamp(1, bounds.w.max(1));
        self.h = self.h.clamp(1, bounds.h.max(1));
        self.x = self
            .x
            .clamp(bounds.x, bounds.x + (bounds.w - self.w).max(0));
        self.y = self
            .y
            .clamp(bounds.y, bounds.y + (bounds.h - self.h).max(0));
        self
    }

    pub fn floating(self, size: Option<(f64, f64)>) -> Self {
        let (width, height) = size.unwrap_or((2.0 / 3.0, 2.0 / 3.0));
        let w = (f64::from(self.w) * width).round() as i32;
        let h = (f64::from(self.h) * height).round() as i32;
        Self {
            x: self.x + (self.w - w) / 2,
            y: self.y + (self.h - h) / 2,
            w,
            h,
        }
        .fit(self)
    }

    fn split(self, ratio: f64, gap: i32) -> [Self; 2] {
        let mut a = self;
        let mut b = self;
        let span = self.w.max(self.h);
        let gap = gap.min((span - 2).max(0));
        let first =
            ((f64::from(span - gap) * ratio).round() as i32).clamp(1, (span - gap - 1).max(1));
        let second = (span - gap - first).max(1);
        if self.w >= self.h {
            a.w = first;
            b.w = second;
            b.x += span - second;
        } else {
            a.h = first;
            b.h = second;
            b.y += span - second;
        }
        [a, b]
    }

    pub fn neighbor_score(self, other: Self, direction: Direction) -> Option<(bool, i32, i32)> {
        let (x, y) = self.center();
        let (ox, oy) = other.center();
        let (ahead, offset, span) = match direction {
            Direction::Left => (x - ox, (oy - y).abs(), self.h + other.h),
            Direction::Right => (ox - x, (oy - y).abs(), self.h + other.h),
            Direction::Up => (y - oy, (ox - x).abs(), self.w + other.w),
            Direction::Down => (oy - y, (ox - x).abs(), self.w + other.w),
        };
        (ahead > 0).then_some((offset * 2 >= span, ahead, offset))
    }
}

#[derive(Debug)]
pub enum Tree {
    Leaf(Id),
    Split {
        children: Box<[Tree; 2]>,
        ratio: f64,
    },
}

impl Tree {
    pub fn insert(&mut self, target: Id, new: Id) -> bool {
        match self {
            Self::Leaf(id) if *id == target => {
                *self = Self::Split {
                    children: Box::new([Self::Leaf(target), Self::Leaf(new)]),
                    ratio: 0.5,
                };
                true
            }
            Self::Leaf(_) => false,
            Self::Split { children, .. } => children.iter_mut().any(|c| c.insert(target, new)),
        }
    }

    // True tells the parent to replace this subtree with its sibling.
    pub fn remove(&mut self, target: Id) -> bool {
        match self {
            Self::Leaf(id) => *id == target,
            Self::Split { children, .. } => {
                for i in 0..2 {
                    if children[i].remove(target) {
                        *self = std::mem::replace(&mut children[1 - i], Self::Leaf(target));
                        break;
                    }
                }
                false
            }
        }
    }

    pub fn swap(&mut self, a: Id, b: Id) {
        match self {
            Self::Leaf(id) if *id == a => *id = b,
            Self::Leaf(id) if *id == b => *id = a,
            Self::Leaf(_) => {}
            Self::Split { children, .. } => {
                for child in children.iter_mut() {
                    child.swap(a, b)
                }
            }
        }
    }

    pub fn arrange(&self, area: Rect, gap: i32, out: &mut Vec<(Id, Rect)>) {
        match self {
            Self::Leaf(id) => out.push((*id, area)),
            Self::Split { children, ratio } => {
                for (child, region) in children.iter().zip(area.split(*ratio, gap)) {
                    child.arrange(region, gap, out);
                }
            }
        }
    }

    pub fn resize(
        &mut self,
        target: Id,
        area: Rect,
        gap: i32,
        horizontal: bool,
        delta: i32,
    ) -> Option<bool> {
        match self {
            Self::Leaf(id) => (*id == target).then_some(false),
            Self::Split { children, ratio } => {
                for (child, region) in children.iter_mut().zip(area.split(*ratio, gap)) {
                    if let Some(resized) = child.resize(target, region, gap, horizontal, delta) {
                        if resized || (area.w >= area.h) != horizontal {
                            return Some(resized);
                        }
                        let span = (area.w.max(area.h) - gap).max(1);
                        *ratio = (*ratio + f64::from(delta) / f64::from(span)).clamp(0.05, 0.95);
                        return Some(true);
                    }
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_focused_leaf_and_collapses_only_its_parent() {
        let mut tree = Tree::Leaf(1);
        tree.insert(1, 2);
        tree.insert(1, 3);
        let area = Rect {
            x: 10,
            y: 30,
            w: 1001,
            h: 700,
        };
        let mut result = Vec::new();
        tree.arrange(area, 5, &mut result);
        assert_eq!(
            result,
            [
                (
                    1,
                    Rect {
                        w: 498,
                        h: 348,
                        ..area
                    }
                ),
                (
                    3,
                    Rect {
                        y: 383,
                        w: 498,
                        h: 347,
                        ..area
                    }
                ),
                (
                    2,
                    Rect {
                        x: 513,
                        w: 498,
                        ..area
                    }
                ),
            ]
        );
        tree.resize(3, area, 5, true, 50);
        tree.remove(1);
        result.clear();
        tree.arrange(area, 5, &mut result);
        assert_eq!(result[0], (3, Rect { w: 548, ..area }));
        assert_eq!(
            result[1],
            (
                2,
                Rect {
                    x: 563,
                    w: 448,
                    ..area
                }
            )
        );
    }

    #[test]
    fn tiny_outputs_and_large_gaps_still_produce_valid_tiles() {
        let area = Rect {
            x: -40,
            y: 2,
            w: 5,
            h: 3,
        };
        for part in area.inset(100).split(0.95, 50) {
            assert!(part.w > 0 && part.h > 0);
            assert_eq!(part, part.fit(area));
        }
    }
}
