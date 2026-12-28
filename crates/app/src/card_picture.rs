// SPDX-License-Identifier: GPL-3.0-or-later

//! Shows a picture from a card. GPUI's own way to show a file isn't for these: a
//! damaged one can make it panic, which closes the app.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{
    Context, IntoElement, ObjectFit, ParentElement, Render, RenderImage, Styled, StyledImage, Task,
    Window, div, img, prelude::*, px,
};
use tx_workshop_report::Picture;

#[derive(Default)]
pub struct CardPicture {
    path: Option<PathBuf>,
    /// `Err` if it can't be shown, and `None` while it is being read.
    shown: Option<Result<Arc<RenderImage>, ()>>,
    reading: Option<Task<()>>,
}

/// Makes a picture for GPUI from red, green, blue and opacity for each dot.
pub fn for_screen(width: u32, height: u32, mut dots: Vec<u8>) -> Option<Arc<RenderImage>> {
    // GPUI wants blue first.
    for dot in dots.as_chunks_mut::<4>().0 {
        dot.swap(0, 2);
    }
    let buffer = image::RgbaImage::from_raw(width, height, dots)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

impl CardPicture {
    /// Reads the picture again, as the file may be another one now.
    pub fn read(&mut self, path: Option<&Path>, cx: &mut Context<Self>) {
        if self.path.as_deref() != path {
            self.path = path.map(Path::to_owned);
            self.show(None, cx);
        }
        self.reading = self.path.clone().map(|path| {
            let work = cx.background_spawn(async move {
                let picture = Picture::open(&path).ok()?;
                for_screen(picture.width(), picture.height(), picture.rgba().to_vec())
            });
            cx.spawn(async move |this, cx| {
                let picture = work.await.ok_or(());
                let _ = this.update(cx, |this, cx| this.show(Some(picture), cx));
            })
        });
    }

    fn show(&mut self, shown: Option<Result<Arc<RenderImage>, ()>>, cx: &mut Context<Self>) {
        if let Some(Ok(old)) = std::mem::replace(&mut self.shown, shown) {
            cx.drop_image(old, None);
        }
        cx.notify();
    }

    #[cfg(test)]
    pub fn is_shown(&self) -> Option<bool> {
        self.shown.as_ref().map(Result::is_ok)
    }
}

impl Render for CardPicture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let place = div()
            .debug_selector(|| "picture".into())
            .w(px(192.))
            .h(px(114.))
            .flex_none();
        match &self.shown {
            None => place,
            Some(Ok(picture)) => place.child(
                img(picture.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            ),
            Some(Err(())) => place.text_xs().child("The app can't show this picture."),
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;

    #[gpui::test]
    async fn a_damaged_picture_is_only_not_shown(cx: &mut TestAppContext) {
        let folder = crate::session::tests::own_folder();
        std::fs::create_dir_all(&folder).unwrap();
        let (good, bad) = (folder.join("good.png"), folder.join("bad.png"));
        image::RgbaImage::new(3, 2).save(&good).unwrap();
        std::fs::write(&bad, damaged_png()).unwrap();
        let picture = cx.new(|_| CardPicture::default());
        let shown = |path: Option<&Path>, cx: &mut TestAppContext| {
            picture.update(cx, |picture, cx| picture.read(path, cx));
            cx.run_until_parked();
            picture.read_with(cx, |picture, _| picture.is_shown())
        };
        assert_eq!(shown(Some(&good), cx), Some(true));
        assert_eq!(shown(Some(&bad), cx), Some(false));
        assert_eq!(shown(Some(&folder.join("gone.png")), cx), Some(false));
        assert_eq!(shown(None, cx), None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// A PNG with a palette that ends in the middle of a colour.
    fn damaged_png() -> Vec<u8> {
        let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut add = |kind: &[u8; 4], data: &[u8]| {
            let body = [kind.as_slice(), data].concat();
            file.extend((data.len() as u32).to_be_bytes());
            file.extend(&body);
            file.extend(crc(&body).to_be_bytes());
        };
        add(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 3, 0, 0, 0]);
        add(b"PLTE", &[1, 2, 3, 4]);
        // One row with the colour 1, not compressed.
        add(b"IDAT", &[0x78, 1, 1, 2, 0, 0xFD, 0xFF, 0, 1, 0, 3, 0, 2]);
        add(b"IEND", &[]);
        file
    }

    fn crc(bytes: &[u8]) -> u32 {
        let next = |crc: u32, byte: &u8| {
            (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
                (crc >> 1) ^ (0xEDB8_8320 * (crc & 1))
            })
        };
        !bytes.iter().fold(!0, next)
    }
}
