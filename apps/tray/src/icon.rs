use std::io::Cursor;

use plumage_client_app::{Face, Look};

const SMALL: &[u8] = include_bytes!("../icons/plumage-24.png");
const LARGE: &[u8] = include_bytes!("../icons/plumage-48.png");

const MARK: [u8; 3] = [0xff; 3];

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

#[derive(Debug, Clone, Copy)]
enum Corner {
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

    pub fn draw(&self, face: Face) -> Vec<Picture> {
        let mark = mark(face);
        let resting = is_resting(face.look);
        let sizes = self.sizes.iter().cloned();
        sizes
            .map(|mut picture| {
                if resting {
                    picture.pixels = picture.pixels.into_iter().map(grey).collect();
                }
                if let Some(sign) = mark {
                    picture.stamp(Corner::Bottom, sign);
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

fn grey([red, green, blue, alpha]: [u8; 4]) -> [u8; 4] {
    let weighted = u32::from(red) * 299 + u32::from(green) * 587 + u32::from(blue) * 114;
    let level = u8::try_from(weighted / 1000).unwrap_or(u8::MAX);
    [level, level, level, alpha]
}

fn is_resting(look: Look) -> bool {
    match look {
        Look::Paused | Look::NoRoost => true,
        Look::Fine | Look::Problem => false,
    }
}

fn mark(face: Face) -> Option<[u8; 5]> {
    if face.is_asking {
        return Some([0b111, 0b101, 0b111, 0b010, 0b010]);
    }
    match face.look {
        Look::Fine => None,
        Look::Paused => Some([0b000, 0b101, 0b101, 0b101, 0b000]),
        Look::Problem => Some([0b010, 0b010, 0b010, 0b000, 0b010]),
        Look::NoRoost => Some([0b100, 0b010, 0b001, 0b010, 0b100]),
    }
}

fn mix(under: u8, over: u8, part: u32, whole: u32) -> u8 {
    let mixed = (u32::from(under) * (whole - part) + u32::from(over) * part) / whole;
    u8::try_from(mixed).unwrap_or(u8::MAX)
}

impl Picture {
    fn stamp(&mut self, corner: Corner, sign: [u8; 5]) {
        let side = self.side;
        let cell = side / 12;
        let (across, top) = match corner {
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
            let [red, green, blue] = MARK;
            let whole = SAMPLES * SAMPLES;
            let [under_red, under_green, under_blue, alpha] = *pixel;
            *pixel = [
                mix(under_red, red, covered, whole),
                mix(under_green, green, covered, whole),
                mix(under_blue, blue, covered, whole),
                mix(alpha, if is_sign { 0 } else { u8::MAX }, covered, whole),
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

    use super::Icons;

    fn face(look: Look, is_asking: bool) -> Face {
        Face {
            look,
            at_work: 0,
            is_asking,
        }
    }

    #[test]
    fn each_of_the_five_states_looks_different() {
        let icons = Icons::load().unwrap();
        let states = [
            (Look::Fine, false),
            (Look::Fine, true),
            (Look::Paused, false),
            (Look::Problem, false),
            (Look::NoRoost, false),
        ];
        let drawn: Vec<_> = states
            .iter()
            .map(|(look, asking)| icons.draw(face(*look, *asking)))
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

    fn is_grey(pixels: &[[u8; 4]]) -> bool {
        let mut visible = pixels.iter().filter(|pixel| pixel[3] > 0).peekable();
        visible.peek().is_some()
            && visible.all(|[red, green, blue, _]| red == green && green == blue)
    }

    #[test]
    fn a_running_roost_is_in_colour_and_a_resting_one_is_grey() {
        let icons = Icons::load().unwrap();
        let states = [
            (Look::Fine, false, false),
            (Look::Fine, true, false),
            (Look::Problem, false, false),
            (Look::Paused, false, true),
            (Look::NoRoost, false, true),
        ];
        for (look, asking, grey) in states {
            for size in icons.draw(face(look, asking)) {
                assert_eq!(is_grey(&size.pixels), grey, "{look:?} {asking}");
            }
        }
    }

    #[test]
    fn the_count_of_plumes_at_work_is_not_drawn() {
        let icons = Icons::load().unwrap();
        let few = icons.draw(Face {
            at_work: 1,
            ..face(Look::Fine, false)
        });
        let many = icons.draw(Face {
            at_work: 9,
            ..face(Look::Fine, false)
        });
        assert_eq!(few, many);
    }
}
