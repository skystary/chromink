use super::*;
use crate::limits::validate_decode;
use windows::core::{Interface, GUID, HSTRING};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PROPVARIANT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Variant::{VT_UI2, VT_UI4};

struct Apartment(bool);
impl Apartment {
    fn enter() -> Result<Self, String> {
        // An existing STA is usable; only successful calls require a matching uninitialize.
        let status = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if status == windows::Win32::Foundation::RPC_E_CHANGED_MODE {
            return Ok(Self(false));
        }
        status.ok().map_err(fail)?;
        Ok(Self(true))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: this guard never leaves the thread that initialized COM.
            unsafe { windows::Win32::System::Com::CoUninitialize() }
        }
    }
}

/// A decoder and, for archive members, the bytes it reads from.
struct Source<'a> {
    factory: IWICImagingFactory,
    decoder: IWICBitmapDecoder,
    _input: Input<'a>,
    _apartment: Apartment,
}

fn fail(error: windows::core::Error) -> String {
    format!("系统解码器：{}", error.message())
}

fn open(input: Input<'_>) -> Result<Source<'_>, String> {
    // SAFETY: COM calls on this thread; the stream's memory is kept in
    // `Source` for as long as the decoder lives.
    unsafe {
        let apartment = Apartment::enter()?;
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(fail)?;
        let decoder = match input {
            Input::Bytes(data) => {
                let stream = factory.CreateStream().map_err(fail)?;
                stream.InitializeFromMemory(data).map_err(fail)?;
                factory.CreateDecoderFromStream(
                    &stream,
                    std::ptr::null(),
                    WICDecodeMetadataCacheOnDemand,
                )
            }
            Input::File(path) => factory.CreateDecoderFromFilename(
                &HSTRING::from(path.as_os_str()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            ),
        }
        .map_err(fail)?;
        Ok(Source {
            factory,
            decoder,
            _input: input,
            _apartment: apartment,
        })
    }
}

/// EXIF orientation of a frame (`System.Photo.Orientation`).
fn orientation(frame: &IWICBitmapFrameDecode) -> Orientation {
    // SAFETY: the PROPVARIANT is read by its type tag and cleared once.
    unsafe {
        let Ok(reader) = frame.GetMetadataQueryReader() else {
            return Orientation::NoTransforms;
        };
        let mut value = PROPVARIANT::default();
        if reader
            .GetMetadataByName(&HSTRING::from("System.Photo.Orientation"), &mut value)
            .is_err()
        {
            return Orientation::NoTransforms;
        }
        let inner = &value.Anonymous.Anonymous;
        let number = match inner.vt {
            VT_UI2 => Some(u32::from(inner.Anonymous.uiVal)),
            VT_UI4 => Some(inner.Anonymous.ulVal),
            _ => None,
        };
        let _ = PropVariantClear(&mut value);
        number
            .and_then(|number| Orientation::from_exif(number.try_into().ok()?))
            .unwrap_or(Orientation::NoTransforms)
    }
}

fn size(frame: &IWICBitmapFrameDecode) -> Result<(u32, u32), String> {
    let (mut width, mut height) = (0, 0);
    // SAFETY: both pointers are live locals.
    unsafe { frame.GetSize(&mut width, &mut height) }.map_err(fail)?;
    validate_decode(width, height)?;
    Ok((width, height))
}

pub fn images(input: Input<'_>, frames: bool) -> Result<Vec<Frame>, String> {
    let source = open(input)?;
    // SAFETY: COM calls on live objects.
    let count = unsafe { source.decoder.GetFrameCount() }.map_err(fail)?;
    let count = if frames { count } else { count.min(1) };
    frame_count(count as usize)?;
    (0..count)
        .map(|index| {
            // SAFETY: `index` is below the frame count.
            let frame = unsafe { source.decoder.GetFrame(index) }.map_err(fail)?;
            Ok((size(&frame)?, orientation(&frame)))
        })
        .collect()
}

/// The frame converted to sRGB when it carries a colour profile.
fn to_srgb(source: &Source<'_>, frame: &IWICBitmapFrameDecode) -> Option<IWICBitmapSource> {
    // SAFETY: COM calls on live objects; the context array outlives the
    // call that fills it.
    unsafe {
        let mut contexts = [Some(source.factory.CreateColorContext().ok()?)];
        let mut count = 0;
        frame.GetColorContexts(&mut contexts, &mut count).ok()?;
        let from = contexts[0].take().filter(|_| count > 0)?;
        let to = source.factory.CreateColorContext().ok()?;
        to.InitializeFromExifColorSpace(1).ok()?;
        let transform = source.factory.CreateColorTransformer().ok()?;
        transform
            .Initialize(frame, &from, &to, &GUID_WICPixelFormat32bppRGBA)
            .ok()?;
        transform.cast().ok()
    }
}

pub fn decode(input: Input<'_>, index: Option<u32>) -> Result<RgbaImage, String> {
    let source = open(input)?;
    // SAFETY: COM calls on live objects; the buffer holds `height` rows
    // of `width * 4` bytes.
    unsafe {
        let frame = source.decoder.GetFrame(index.unwrap_or(0)).map_err(fail)?;
        let (width, height) = size(&frame)?;
        let input: IWICBitmapSource = match to_srgb(&source, &frame) {
            Some(converted) => converted,
            None => frame.cast().map_err(fail)?,
        };
        let converter = source.factory.CreateFormatConverter().map_err(fail)?;
        converter
            .Initialize(
                &input,
                &GUID_WICPixelFormat32bppRGBA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(fail)?;
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        converter
            .CopyPixels(std::ptr::null(), width * 4, &mut pixels)
            .map_err(fail)?;
        RgbaImage::from_raw(width, height, pixels).ok_or_else(|| "系统解码器：尺寸无效".into())
    }
}

pub fn is_raw(input: Input<'_>) -> bool {
    // SAFETY: COM call on a live decoder.
    open(input).is_ok_and(|source| unsafe {
        source.decoder.GetContainerFormat() == Ok::<GUID, _>(GUID_ContainerFormatRaw)
    })
}

pub(super) fn known_folder(id: &windows::core::GUID) -> Option<std::path::PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT},
    };
    // SAFETY: the shell returns a terminated, task-allocated wide string.
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let value = OsString::from_wide(path.as_wide());
        CoTaskMemFree(Some(path.0.cast()));
        Some(value.into())
    }
}
