//! From pictures of printed and written letters to outlines. It knows geometry and gray pictures
//! only: no font, no command, no window.
//!
//! | Module | From | To |
//! |---|---|---|
//! | [`page`] | a scan or photo | a straight page on even paper |
//! | [`adjust`] | a scan, numbers and a mask | the part behind a letter, as it is shown |
//! | [`ink`] | the page | what is ink, without dust and stains, and the size of the type |
//! | `columns` | the ink | blocks of text in the order of reading |
//! | `lines` | a block | the lines of text and their baselines |
//! | `letters` | a line | its pieces, and where they may be cut or joined |
//! | `alone` | a letter that is in no line | its size |
//! | [`names`] | the pieces, typed text | a name and a doubt for each letter |
//! | [`reading`] | all of the above for several pages | the letters; a change recalculates what depends on it |
//! | [`tidy`] | the chosen handwritten examples of a letter | the same with one height, foot and pen |
//! | [`average`] | several pictures of one letter | one picture, and the order of the examples, best first |
//! | [`drawn`] | which examples of a letter are taken | the picture of each drawing, and the room beside it |
//! | [`ends`] | the picture of a letter of joined writing | the same with its ends where the next letters begin |
//! | [`outline`] | one picture of a letter | closed cubic paths in font units |
//!
//! Pictures are input from outside: sizes and numbers are limited, and long work asks `cancel`
//! whether to go on and says how far it is ([`progress`]).

pub mod adjust;
mod alone;
pub mod average;
mod columns;
pub mod drawn;
pub mod ends;
pub mod forms;
pub mod ink;
mod letters;
mod lines;
pub mod names;
pub mod outline;
pub mod page;
mod pieces;
pub mod progress;
mod raster;
pub mod reading;
mod threads;
pub mod tidy;

use std::fmt;

/// Most pixels one picture may have.
pub const MAX_PIXELS: u64 = 1 << 26;

/// What is on the pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// The same sort of type printed again and again.
    #[default]
    Print,
    Handwriting,
}

/// A gray picture: one byte of ink per pixel (0 paper, 255 ink), rows from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    width: u32,
    height: u32,
    ink: Vec<u8>,
}

impl Picture {
    /// The size is checked before the data.
    pub fn new(width: u32, height: u32, ink: Vec<u8>) -> Result<Self, Error> {
        if width == 0 || height == 0 {
            return Err(Error::Empty);
        }
        let n = u64::from(width) * u64::from(height);
        if n > MAX_PIXELS {
            return Err(Error::TooLarge);
        }
        if usize::try_from(n).ok() != Some(ink.len()) {
            return Err(Error::BadPixels);
        }
        Ok(Self { width, height, ink })
    }

    /// The ink of a picture with four bytes a pixel, red, green, blue and how much covers, on white paper.
    pub fn of_colours(width: u32, height: u32, pixels: &[u8]) -> Result<Self, Error> {
        if u64::from(width) * u64::from(height) > MAX_PIXELS {
            return Err(Error::TooLarge);
        }
        let mut ink = vec![0; pixels.len() / 4];
        threads::each_band(&mut ink, 1 << 12, 8, |n, ink| {
            for (ink, pixel) in ink.iter_mut().zip(pixels.chunks_exact(4).skip(n << 12)) {
                let &[r, g, b, a] = pixel else { continue };
                let a = u32::from(a);
                let [r, g, b] = [r, g, b].map(|c| (u32::from(c) * a + 255 * (255 - a)) / 255);
                *ink = 255 - ((77 * r + 150 * g + 29 * b) >> 8).min(255) as u8;
            }
        });
        Picture::new(width, height, ink)
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn ink(&self) -> &[u8] {
        &self.ink
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The picture has no pixels, or there is no picture.
    Empty,
    /// More than [`MAX_PIXELS`] pixels.
    TooLarge,
    /// The data does not match the size.
    BadPixels,
    /// A setting out of its range.
    BadSetting(&'static str),
    /// More contours or more outline than is traced.
    TooDetailed,
    /// No letters on the page.
    NoText,
    /// `cancel` said to stop.
    Cancelled,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Empty => write!(f, "the image has no pixels to trace"),
            Error::TooLarge => write!(f, "the image is too large; at most {MAX_PIXELS} pixels are traced"),
            Error::BadPixels => write!(f, "the pixel data does not match the image size"),
            Error::BadSetting(what) => write!(f, "{what}"),
            Error::TooDetailed => write!(f, "the image has too much detail to trace; raise the threshold or clean up the image"),
            Error::NoText => write!(f, "no letters were found on the page"),
            Error::Cancelled => write!(f, "cancelled"),
        }
    }
}

impl std::error::Error for Error {}
