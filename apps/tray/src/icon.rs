use std::io::Cursor;

use plumage_client_app::{Face, Look};

const SMALL: &[u8] = include_bytes!("../icons/plumage-24.png");
const LARGE: &[u8] = include_bytes!("../icons/plumage-48.png");

const NAVY: [u8; 3] = [0x2a, 0x1f, 0x6b];
const AMBER: [u8; 3] = [0x9a, 0x5b, 0x00];
const RED: [u8; 3] = [0xd9, 0x2d, 0x20];
const YELLOW: [u8; 3] = [0xf5, 0xb5, 0x1e];
const WHITE: [u8; 3] = [0xff; 3];

const SAMPLES: u32 = 4;
const SIGN_WIDTH: u32 = 3;
const SIGN_HEIGHT: u32 = 5;

#[derive(Debug, thiserror::Error)]
pub enum IconError {
    #[error("an icon that comes with the program cannot be read")]
    Unreadable(#[source] png::DecodingError),
    #[error("an icon that comes with the program is not a square with colours and transparency")]
    OtherKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counting {
    InTheIcon,
    Beside,
}

impl Counting {
    pub const ON_THIS_SYSTEM: Self = if cfg!(target_os = "macos") {
        Self::Beside
    } else {
        Self::InTheIcon
    };
}

#[derive(Debug, Clone, Copy)]
enum Corner {
    Top,
    Bottom,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub side: u32,
    pub pixels: Vec<[u8; 4]>,
}

#[derive(Debug, Clone)]
pub struct Icons {
    sizes: Vec<Picture>,
}

impl Icons {
    pub fn load() -> Result<Self, IconError> {
        let sizes = [SMALL, LARGE].map(read).into_iter();
        Ok(Self {
            sizes: sizes.collect::<Result<_, _>>()?,
        })
    }

    pub fn draw(&self, face: Face, counting: Counting) -> Vec<Picture> {
        let badge = badge(face, counting);
        let sizes = self.sizes.iter().cloned();
        sizes
            .map(|mut picture| {
                match face.look {
                    Look::Fine | Look::Problem => {}
                    Look::Paused => picture.fade(3),
                    Look::NoRoost => picture.fade(2),
                }
                if let Some((sign, colour)) = badge {
                    picture.stamp(Corner::Bottom, sign, colour);
                }
                if face.is_asking {
                    picture.stamp(Corner::Top, [0; 5], YELLOW);
                }
                picture
            })
            .collect()
    }
}

fn read(png: &[u8]) -> Result<Picture, IconError> {
    let mut reader = png::Decoder::new(Cursor::new(png))
        .read_info()
        .map_err(IconError::Unreadable)?;
    let mut bytes = vec![0; reader.output_buffer_size().ok_or(IconError::OtherKind)?];
    let info = reader
        .next_frame(&mut bytes)
        .map_err(IconError::Unreadable)?;
    let kind = (info.color_type, info.bit_depth);
    if info.width != info.height || kind != (png::ColorType::Rgba, png::BitDepth::Eight) {
        return Err(IconError::OtherKind);
    }
    let (pixels, _) = bytes.as_chunks::<4>();
    Ok(Picture {
        side: info.width,
        pixels: pixels.to_vec(),
    })
}

fn badge(face: Face, counting: Counting) -> Option<([u8; 5], [u8; 3])> {
    let at_work = face.at_work;
    match face.look {
        Look::NoRoost => None,
        Look::Paused => Some(([0b000, 0b101, 0b101, 0b101, 0b000], AMBER)),
        Look::Problem => Some(([0b010, 0b010, 0b010, 0b000, 0b010], RED)),
        Look::Fine if at_work == 0 || counting == Counting::Beside => None,
        Look::Fine => Some((digit(at_work), NAVY)),
    }
}

fn digit(count: usize) -> [u8; 5] {
    match count {
        1 => [0b010, 0b110, 0b010, 0b010, 0b111],
        2 => [0b111, 0b001, 0b111, 0b100, 0b111],
        3 => [0b111, 0b001, 0b111, 0b001, 0b111],
        4 => [0b101, 0b101, 0b111, 0b001, 0b001],
        5 => [0b111, 0b100, 0b111, 0b001, 0b111],
        6 => [0b111, 0b100, 0b111, 0b101, 0b111],
        7 => [0b111, 0b001, 0b001, 0b010, 0b010],
        8 => [0b111, 0b101, 0b111, 0b101, 0b111],
        9 => [0b111, 0b101, 0b111, 0b001, 0b111],
        _ => [0b000, 0b010, 0b111, 0b010, 0b000],
    }
}

fn mix(under: u8, over: u8, part: u32, whole: u32) -> u8 {
    let mixed = (u32::from(under) * (whole - part) + u32::from(over) * part) / whole;
    u8::try_from(mixed).unwrap_or(u8::MAX)
}

impl Picture {
    fn fade(&mut self, quarters: u32) {
        for [red, green, blue, alpha] in &mut self.pixels {
            let sum = u32::from(*red) * 3 + u32::from(*green) * 6 + u32::from(*blue);
            let grey = u8::try_from(sum / 10).unwrap_or(u8::MAX);
            (*red, *green, *blue) = (grey, grey, grey);
            *alpha = mix(0, *alpha, quarters, 4);
        }
    }

    fn stamp(&mut self, corner: Corner, sign: [u8; 5], colour: [u8; 3]) {
        let side = self.side;
        let cell = side / 12;
        let (across, top) = match corner {
            Corner::Top => (cell * 5, 0),
            Corner::Bottom => (cell * 7, side - cell * 7),
        };
        let left = side - across;
        let sign_left = left + (across - SIGN_WIDTH * cell) / 2;
        let sign_top = top + (across - SIGN_HEIGHT * cell) / 2;
        let places = (0..side).flat_map(|y| (0..side).map(move |x| (x, y)));
        for ((x, y), pixel) in places.zip(&mut self.pixels) {
            let covered = disc_covers((x, left), (y, top), across);
            if covered == 0 {
                continue;
            }
            let column = x.checked_sub(sign_left).map(|x| x / cell);
            let row = y.checked_sub(sign_top).map(|y| y / cell);
            let is_sign = column.zip(row).is_some_and(|(column, row)| {
                let mut rows = (0..SIGN_HEIGHT).zip(sign);
                column < SIGN_WIDTH
                    && rows.any(|(at, bits)| at == row && bits >> (2 - column) & 1 == 1)
            });
            let [red, green, blue] = if is_sign { WHITE } else { colour };
            let whole = SAMPLES * SAMPLES;
            let [under_red, under_green, under_blue, alpha] = *pixel;
            *pixel = [
                mix(under_red, red, covered, whole),
                mix(under_green, green, covered, whole),
                mix(under_blue, blue, covered, whole),
                mix(alpha, u8::MAX, covered, whole),
            ];
        }
    }
}

fn disc_covers((x, left): (u32, u32), (y, top): (u32, u32), across: u32) -> u32 {
    let steps = 2 * SAMPLES;
    let radius = across * SAMPLES;
    let distance = |pixel: u32, sample: u32, from: u32| {
        (pixel * steps + 2 * sample + 1).abs_diff(from * steps + radius)
    };
    let samples = (0..SAMPLES).flat_map(|down| (0..SAMPLES).map(move |right| (right, down)));
    let inside = samples.filter(|(right, down)| {
        distance(x, *right, left).pow(2) + distance(y, *down, top).pow(2) <= radius.pow(2)
    });
    u32::try_from(inside.count()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use plumage_client_app::{Face, Look};

    use super::{Counting, Icons};

    fn face((look, at_work, is_asking): (Look, usize, bool)) -> Face {
        Face {
            look,
            at_work,
            is_asking,
        }
    }

    #[test]
    fn every_state_and_count_looks_different() {
        let icons = Icons::load().unwrap();
        let mut states = Vec::new();
        for is_asking in [false, true] {
            states.extend((0..=10).map(|count| (Look::Fine, count, is_asking)));
            let others = [Look::Problem, Look::Paused, Look::NoRoost];
            states.extend(others.map(|look| (look, 0, is_asking)));
        }
        let drawn: Vec<_> = states
            .iter()
            .map(|state| icons.draw(face(*state), Counting::InTheIcon))
            .collect();
        for (index, one) in drawn.iter().enumerate() {
            let sides: Vec<_> = one
                .iter()
                .map(|size| (size.side, size.pixels.len()))
                .collect();
            assert_eq!(sides, [(24, 24 * 24), (48, 48 * 48)]);
            assert!(!drawn[index + 1..].contains(one), "{:?}", states[index]);
        }
    }

    #[test]
    fn a_count_shown_beside_the_icon_is_not_drawn_in_it() {
        let icons = Icons::load().unwrap();
        let plain = icons.draw(face((Look::Fine, 0, false)), Counting::InTheIcon);
        let beside = icons.draw(face((Look::Fine, 3, false)), Counting::Beside);
        assert_eq!(beside, plain);
    }
}
