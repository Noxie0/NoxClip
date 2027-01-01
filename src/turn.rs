//! Videos that are stored lying on their side. Phones always store them the
//! same way and only write down how they were held.

/// How far a stored picture has to be turned clockwise to stand upright.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Turn {
    #[default]
    None,
    Right,
    Half,
    Left,
}

/// So many rows are filled at a time: each takes one pixel after another from
/// the same few places in memory, which keeps the processor's cache useful.
const ROWS: usize = 16;

impl Turn {
    pub fn by_degrees(clockwise: u32) -> Self {
        match clockwise {
            90 => Self::Right,
            180 => Self::Half,
            270 => Self::Left,
            _ => Self::None,
        }
    }

    pub fn is_none(self) -> bool {
        self == Self::None
    }

    /// Width and height once it is turned, and from there back again.
    pub fn size<T>(self, (w, h): (T, T)) -> (T, T) {
        if matches!(self, Self::Right | Self::Left) { (h, w) } else { (w, h) }
    }

    /// Turns a picture of `w` pixels a row into `to`, which has as many pixels.
    pub fn pixels<T: Copy>(self, from: &[T], w: usize, to: &mut [T]) {
        let h = from.len() / w.max(1);
        assert!(w * h == from.len() && to.len() == from.len());
        match self {
            Self::None => to.copy_from_slice(from),
            Self::Half => to.iter_mut().zip(from.iter().rev()).for_each(|(to, from)| *to = *from),
            _ if h == 0 => {}
            _ => {
                for (n, rows) in to.chunks_mut(ROWS * h).enumerate() {
                    for (y, line) in from.chunks_exact(w).enumerate() {
                        let x = if self == Self::Right { h - 1 - y } else { y };
                        for (r, row) in rows.chunks_exact_mut(h).enumerate() {
                            let along = n * ROWS + r;
                            row[x] = line[if self == Self::Right { along } else { w - 1 - along }];
                        }
                    }
                }
            }
        }
    }

    /// The same for a picture as NV12, tightly packed and of an even size.
    pub fn nv12(self, from: &[u8], (w, h): (usize, usize)) -> Vec<u8> {
        let mut to = vec![0; w * h * 3 / 2];
        let (light, colours) = from[..w * h * 3 / 2].split_at(w * h);
        let (to_light, to_colours) = to.split_at_mut(w * h);
        self.pixels(light, w, to_light);
        self.pixels(colours.as_chunks::<2>().0, w / 2, to_colours.as_chunks_mut::<2>().0);
        to
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turned(turn: Turn, from: &[u8], w: usize) -> Vec<u8> {
        let mut to = vec![0; from.len()];
        turn.pixels(from, w, &mut to);
        to
    }

    #[test]
    fn pictures_are_turned() {
        // 1 2 3
        // 4 5 6
        let from = [1, 2, 3, 4, 5, 6];
        assert_eq!(turned(Turn::Right, &from, 3), [4, 1, 5, 2, 6, 3]);
        assert_eq!(turned(Turn::Left, &from, 3), [3, 6, 2, 5, 1, 4]);
        assert_eq!(turned(Turn::Half, &from, 3), [6, 5, 4, 3, 2, 1]);
        assert_eq!(turned(Turn::None, &from, 3), from);
        assert_eq!((Turn::Right.size((3, 2)), Turn::Half.size((3, 2))), ((2, 3), (3, 2)));
    }

    #[test]
    fn four_quarters_are_a_whole_turn() {
        // More rows than are filled at a time, and none that comes out even.
        let (w, h) = (53, 37);
        let from: Vec<u8> = (0..w * h).map(|n| (n * 7 % 251) as u8).collect();
        let right = turned(Turn::Right, &from, w);
        assert_eq!(turned(Turn::Right, &right, h), turned(Turn::Half, &from, w));
        assert_eq!(turned(Turn::Left, &right, h), from);
        assert!(turned(Turn::Right, &[], 4).is_empty() && turned(Turn::Left, &[], 0).is_empty());
    }

    #[test]
    fn colours_stay_together() {
        let light: Vec<u8> = (0..16).collect();
        let from = [&light[..], &[100, 200, 101, 201, 102, 202, 103, 203]].concat();
        let to = Turn::Right.nv12(&from, (4, 4));
        assert_eq!(to[..4], [12, 8, 4, 0]);
        assert_eq!(to[16..], [102, 202, 100, 200, 103, 203, 101, 201]);
    }
}
