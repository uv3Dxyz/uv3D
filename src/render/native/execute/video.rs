use super::*;

// Windows' media stack can seek local video files without a command line decoder.
use std::path::Path;
use windows::{
    Foundation::TimeSpan,
    Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode,
        ExifOrientationMode,
    },
    Media::Editing::{MediaClip, MediaComposition, VideoFramePrecision},
    Storage::StorageFile,
    core::HSTRING,
};

fn decode(path: &Path, index: u32) -> windows::core::Result<image::RgbaImage> {
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))?.join()?;
    let clip = MediaClip::CreateFromFileAsync(&file)?.join()?;
    let props = clip.GetVideoEncodingProperties()?;
    let (w, h) = (props.Width()?, props.Height()?);
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return Err(windows::core::Error::from(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Unsupported video size",
        )));
    }
    let fps = props.FrameRate()?;
    let ticks = 10_000_000.0 * fps.Denominator()? as f64 / fps.Numerator()?.max(1) as f64;
    let last = clip.OriginalDuration()?.Duration.saturating_sub(1).max(0);
    let at = TimeSpan {
        Duration: ((index as f64 * ticks).round() as i64).min(last),
    };
    let movie = MediaComposition::new()?;
    movie.Clips()?.Append(&clip)?;
    let stream = movie
        .GetThumbnailAsync(at, w as i32, h as i32, VideoFramePrecision::NearestFrame)?
        .join()?;
    let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
    let rgba = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Rgba8,
            BitmapAlphaMode::Straight,
            &BitmapTransform::new()?,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .join()?
        .DetachPixelData()?;
    image::RgbaImage::from_raw(decoder.PixelWidth()?, decoder.PixelHeight()?, rgba.to_vec())
        .ok_or_else(windows::core::Error::empty)
}
pub(super) fn frame(path: &Path, index: u32, stop: &AtomicBool) -> Result<Image, String> {
    check(stop)?;
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    let image = decode(&path, index).map_err(|e| {
        format!(
            "Cannot decode {} with the available Windows codecs. {e}",
            path.display()
        )
    })?;
    composite::linear(&image, stop)
}

#[test]
#[ignore = "requires Windows media codecs"]
fn local_movie_frame() {
    use windows::UI::Color;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.mp4");
    std::fs::File::create(&path).unwrap();
    let movie = MediaComposition::new().unwrap();
    for color in [
        Color {
            A: 255,
            R: 255,
            G: 0,
            B: 0,
        },
        Color {
            A: 255,
            R: 0,
            G: 255,
            B: 0,
        },
    ] {
        let clip = MediaClip::CreateFromColor(
            color,
            TimeSpan {
                Duration: 5_000_000,
            },
        )
        .unwrap();
        movie.Clips().unwrap().Append(&clip).unwrap();
    }
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))
        .unwrap()
        .join()
        .unwrap();
    let status = movie.RenderToFileAsync(&file).unwrap().join().unwrap();
    assert_eq!(
        status,
        windows::Media::Transcoding::TranscodeFailureReason::None
    );
    let a = frame(&path, 0, &false.into()).unwrap();
    let b = frame(&path, 20, &false.into()).unwrap();
    assert!(a.get_pixel(10, 10)[0] > 0.8);
    assert!(b.get_pixel(10, 10)[1] > 0.8);
}
