//! From pictures of printed and written letters to outlines. It knows geometry and gray pictures
//! only: no font, no command, no window.
//!
//! | Module | From | To |
//! |---|---|---|
//! | [`average`] | several pictures of one letter | one picture, and the order of the examples, best first |
//! | [`outline`] | one picture of a letter | closed cubic paths in font units |
//!
//! Pictures are input from outside: sizes and numbers are limited, and long work asks `cancel`
//! whether to go on.

pub mod average;
pub mod outline;
mod raster;

use std::fmt;

/// Most pixels one picture may have.
pub const MAX_PIXELS: u64 = 1 << 26;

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
            Error::Cancelled => write!(f, "cancelled"),
        }
    }
}

impl std::error::Error for Error {}
