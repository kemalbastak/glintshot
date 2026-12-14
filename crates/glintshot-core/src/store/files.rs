use std::path::{Path, PathBuf};

use crate::fs_port::{FsError, FsPort};
use crate::geometry::PhysSize;
use crate::history::ClipImage;
use crate::history::limits::{MAX_IMAGE_PIXELS, THUMB_MAX_EDGE};
use crate::image_ops::{ImageOpsError, PngSpeed, encode_png, resize, thumbnail};

use super::model::HistoryPaths;

const THUMB_BOX: PhysSize = PhysSize {
    width: THUMB_MAX_EDGE,
    height: THUMB_MAX_EDGE,
};

pub(super) struct EncodedImage {
    pub(super) png: Vec<u8>,
    pub(super) thumb: Vec<u8>,
    pub(super) size: PhysSize,
    pub(super) reduced: bool,
}

impl EncodedImage {
    pub(super) fn from_clip(image: ClipImage) -> Result<Self, ImageOpsError> {
        let ClipImage {
            rgba,
            width,
            height,
            png,
        } = image;
        let size = storable_size(width, height);
        let reduced = size != PhysSize { width, height };
        let (rgba, png) = if reduced {
            let resized = resize(&rgba, width, height, size)?;
            drop(rgba);
            (resized, None)
        } else {
            (rgba, png)
        };
        let thumb = thumb_of(&rgba, size)?;
        let png = match png {
            Some(png) => png,
            None => encode_png(&rgba, size.width, size.height, PngSpeed::Fast)?,
        };
        Ok(Self {
            png,
            thumb,
            size,
            reduced,
        })
    }

    pub(super) fn byte_len(&self) -> u64 {
        (self.png.len() + self.thumb.len()) as u64
    }
}

pub(super) fn thumb_of(rgba: &[u8], size: PhysSize) -> Result<Vec<u8>, ImageOpsError> {
    thumbnail(rgba, size.width, size.height, THUMB_BOX).map(|(png, _)| png)
}

fn storable_size(width: u32, height: u32) -> PhysSize {
    let pixels = u64::from(width) * u64::from(height);
    if pixels <= MAX_IMAGE_PIXELS {
        return PhysSize { width, height };
    }
    let scale = (MAX_IMAGE_PIXELS as f64 / pixels as f64).sqrt();
    let side = |length: u32, max: u64| ((f64::from(length) * scale) as u64).clamp(1, max) as u32;
    let width = side(width, MAX_IMAGE_PIXELS);
    PhysSize {
        width,
        height: side(height, MAX_IMAGE_PIXELS / u64::from(width)),
    }
}

pub(super) struct StagedFile {
    path: PathBuf,
    target: PathBuf,
}

impl StagedFile {
    fn new(dir: &Path, name: &str, tag: &str) -> Self {
        Self {
            path: dir.join(format!("{name}.{tag}.tmp")),
            target: dir.join(name),
        }
    }

    pub(super) fn publish(&mut self, fs: &dyn FsPort) -> Result<(), FsError> {
        fs.rename(&self.path, &self.target)?;
        self.path.clone_from(&self.target);
        Ok(())
    }

    pub(super) fn discard(&self, fs: &dyn FsPort) {
        unlink(fs, &self.path);
    }
}

pub(super) struct StagedImage {
    image: StagedFile,
    thumb: StagedFile,
}

impl StagedImage {
    pub(super) fn write(
        fs: &dyn FsPort,
        paths: &HistoryPaths,
        name: &str,
        tag: &str,
        encoded: &EncodedImage,
    ) -> Result<Self, FsError> {
        let staged = Self {
            image: StagedFile::new(&paths.images, name, tag),
            thumb: StagedFile::new(&paths.thumbs, name, tag),
        };
        let written = fs
            .write_new(&staged.image.path, &encoded.png, true)
            .and_then(|()| fs.write_new(&staged.thumb.path, &encoded.thumb, true));
        if let Err(error) = written {
            staged.discard(fs);
            return Err(error);
        }
        Ok(staged)
    }

    pub(super) fn publish(&mut self, fs: &dyn FsPort) -> Result<(), FsError> {
        self.image.publish(fs)?;
        self.thumb.publish(fs)
    }

    pub(super) fn discard(&self, fs: &dyn FsPort) {
        self.image.discard(fs);
        self.thumb.discard(fs);
    }
}

pub(super) fn stage_thumb(
    fs: &dyn FsPort,
    paths: &HistoryPaths,
    name: &str,
    tag: &str,
    thumb: &[u8],
) -> Result<StagedFile, FsError> {
    let staged = StagedFile::new(&paths.thumbs, name, tag);
    if let Err(error) = fs.write_new(&staged.path, thumb, true) {
        staged.discard(fs);
        return Err(error);
    }
    Ok(staged)
}

pub(super) fn unlink(fs: &dyn FsPort, path: &Path) {
    match fs.remove_file(path) {
        Ok(()) | Err(FsError::NotFound) => {}
        Err(error) => tracing::warn!(code = "history_unlink_failed", error = %error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storable_size_is_at_most_50_megapixels() {
        for ((width, height), expected) in [
            ((10_000, 5_000), (10_000, 5_000)),
            ((20_000, 10_000), (10_000, 5_000)),
            ((200_000_000, 1), (50_000_000, 1)),
            ((1, 200_000_000), (1, 50_000_000)),
        ] {
            let size = storable_size(width, height);
            assert_eq!((size.width, size.height), expected, "{width}x{height}");
        }
    }
}
