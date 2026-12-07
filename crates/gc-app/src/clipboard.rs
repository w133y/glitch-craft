//! Системний буфер обміну: копіювати результат, вставити зображення (або скопійований файл).
use gc_core::Image;

/// Скопіювати зображення в буфер.
pub fn copy_image(img: &Image) -> Result<(), String> {
    let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    cb.set_image(arboard::ImageData {
        width: img.width() as usize,
        height: img.height() as usize,
        bytes: std::borrow::Cow::Borrowed(img.as_raw()),
    })
    .map_err(|e| e.to_string())
}

/// Зображення з буфера: пікселі або перший скопійований файл-зображення.
/// `Ok(None)` — у буфері немає зображення.
pub fn paste_image() -> Result<Option<(Image, Option<String>)>, String> {
    let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    if let Ok(data) = cb.get_image() {
        let img = Image::from_raw(
            data.width as u32,
            data.height as u32,
            data.bytes.into_owned(),
        );
        return Ok(img.map(|i| (i, None)));
    }
    if let Ok(files) = cb.get().file_list() {
        for f in files {
            if let Ok(img) = image::open(&f) {
                let name = f.file_stem().map(|n| n.to_string_lossy().to_string());
                return Ok(Some((img.to_rgba8(), name)));
            }
        }
    }
    Ok(None)
}
