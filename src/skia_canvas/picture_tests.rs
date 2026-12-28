//! Pictures and icons, pixel by pixel. The files are made here.

use super::desktop::{gtk_animations, kde_animations};
use super::pictures::read;
use super::tests::{INK, INK_PIXEL, at, pixels, rect, surface};
use super::*;
use image::{DynamicImage, ImageFormat, ImageReader, Rgba, RgbaImage};
use std::io::Cursor;
use std::path::PathBuf;

const FORMATS: [ImageFormat; 5] = [
    ImageFormat::Png,
    ImageFormat::Gif,
    ImageFormat::Bmp,
    ImageFormat::Ico,
    ImageFormat::Jpeg,
];

fn encoded(image: &RgbaImage, format: ImageFormat) -> Vec<u8> {
    let image = DynamicImage::ImageRgba8(image.clone());
    // JPEG has no transparency.
    let image = match format {
        ImageFormat::Jpeg => DynamicImage::ImageRgb8(image.into_rgb8()),
        _ => image,
    };
    let mut file = Cursor::new(Vec::new());
    image
        .write_to(&mut file, format)
        .expect("the picture as a file");
    file.into_inner()
}

/// `bytes` read as a file called `name`, over a white background.
fn decoded(name: &str, bytes: &[u8]) -> Option<Picture> {
    let folder = std::env::temp_dir();
    let path: PathBuf = folder.join(format!("lightline-{}-{name}", std::process::id()));
    std::fs::write(&path, bytes).expect("write the picture");
    let picture = Picture::decode(&path, 0xff_ff_ff);
    let _ = std::fs::remove_file(&path);
    picture
}

/// A picture of `rows`, each value a gray.
fn grays(rows: &[&[u8]]) -> Picture {
    let bgrx: Vec<u8> = rows
        .iter()
        .flat_map(|row| row.iter())
        .flat_map(|gray| [*gray, *gray, *gray, 9])
        .collect();
    Picture::from_bgrx(rows[0].len() as i32, rows.len() as i32, &bgrx, 1.0).expect("a picture")
}

/// `picture` drawn `width` by `height`, its blue parts.
fn drawn(picture: &Picture, width: i32, height: i32) -> Vec<u32> {
    let surface = surface(width, height);
    picture.draw(surface.canvas(), rect(0, 0, width, height));
    pixels(&surface).iter().map(|pixel| pixel & 0xff).collect()
}

#[test]
fn each_kind_of_file_is_read_by_what_is_in_it() {
    let (red, green) = (Rgba([255, 0, 0, 255]), Rgba([0, 255, 0, 255]));
    let image = RgbaImage::from_fn(4, 2, |x, _| if x < 3 { red } else { green });
    for format in FORMATS {
        // The name says nothing true.
        let picture = decoded(&format!("{format:?}.txt"), &encoded(&image, format))
            .unwrap_or_else(|| panic!("{format:?} is read"));
        assert_eq!((picture.width, picture.height), (4, 2), "{format:?}");
        assert_eq!(picture.density, 1.0);
        let shown = surface(4, 2);
        picture.draw(shown.canvas(), rect(0, 0, 4, 2));
        if format == ImageFormat::Jpeg {
            // Near enough: it isn't exact, least of all at an edge.
            let [_, r, g, b] = at(&shown, 0, 0).to_be_bytes();
            assert!(r > 200 && g < 60 && b < 60, "{r} {g} {b}");
        } else {
            let row = [0xff_00_00, 0xff_00_00, 0xff_00_00, 0x00_ff_00];
            assert_eq!(pixels(&shown), [row, row].concat(), "{format:?}");
        }
    }
}

#[test]
fn a_see_through_picture_is_over_its_background() {
    let image = RgbaImage::from_fn(3, 1, |x, _| Rgba([0, 0, 0, [0, 128, 255][x as usize]]));
    let picture = decoded("clear.png", &encoded(&image, ImageFormat::Png)).expect("a picture");
    // White, then half and all of black.
    assert_eq!(drawn(&picture, 3, 1), [255, 127, 0]);
}

#[test]
fn a_broken_file_is_no_picture_and_no_panic() {
    let image = RgbaImage::from_fn(5, 4, |x, y| Rgba([x as u8 * 50, y as u8 * 60, 7, 200]));
    let try_reading = |bytes: &[u8]| {
        let reader = ImageReader::new(Cursor::new(bytes));
        reader.with_guessed_format().ok().and_then(read)
    };
    for format in FORMATS {
        let whole = encoded(&image, format);
        assert!(try_reading(&whole).is_some(), "{format:?}");
        for length in 0..whole.len() {
            try_reading(&whole[..length]);
        }
        for index in 0..whole.len() {
            for wrong in [0, 0xff] {
                let mut bytes = whole.clone();
                bytes[index] = wrong;
                try_reading(&bytes);
            }
        }
    }
    assert!(decoded("empty.png", b"").is_none());
    assert!(decoded("text.png", b"not a picture at all").is_none());
    assert!(Picture::decode(&std::env::temp_dir(), 0).is_none());
    assert!(Picture::decode("/no/such/file.png".as_ref(), 0).is_none());
}

#[test]
fn a_file_that_claims_to_be_enormous_is_refused() {
    let image = RgbaImage::from_pixel(1, 1, Rgba([1, 2, 3, 255]));
    let mut file = encoded(&image, ImageFormat::Bmp);
    // Its width and height, after the 14 bytes of the file's header.
    file[18..22].copy_from_slice(&60_000i32.to_le_bytes());
    file[22..26].copy_from_slice(&60_000i32.to_le_bytes());
    assert!(decoded("huge.bmp", &file).is_none());
}

#[test]
fn smaller_pictures_average_what_they_cover() {
    assert_eq!(drawn(&grays(&[&[0, 100, 200, 40]]), 2, 1), [50, 120]);
    // One and a half pixels for each.
    assert_eq!(drawn(&grays(&[&[30, 60, 90]]), 2, 1), [40, 80]);
    let square = grays(&[&[0, 40], &[80, 200]]);
    assert_eq!(drawn(&square, 1, 1), [80]);
    assert_eq!(drawn(&square, 2, 1), [40, 120]);
    assert_eq!(drawn(&square, 1, 2), [20, 140]);
}

#[test]
fn larger_pictures_go_from_one_pixel_to_the_next() {
    assert_eq!(drawn(&grays(&[&[0, 200]]), 4, 1), [0, 50, 150, 200]);
    assert_eq!(drawn(&grays(&[&[0], &[200]]), 1, 4), [0, 50, 150, 200]);
}

#[test]
fn one_color_stays_that_color_at_any_size() {
    let picture = grays(&[&[77u8; 7][..]; 5]);
    for (width, height) in [(3, 2), (7, 2), (20, 11), (1, 1), (6, 30)] {
        let shown = drawn(&picture, width, height);
        assert!(shown.iter().all(|gray| *gray == 77), "{width}x{height}");
    }
}

#[test]
fn a_picture_drawn_again_is_the_same_and_keeps_to_the_clip() {
    let picture = grays(&[&[10, 90, 170, 250], &[20, 80, 160, 240]]);
    let small = drawn(&picture, 2, 1);
    let large = drawn(&picture, 6, 3);
    assert_eq!(drawn(&picture, 2, 1), small);
    assert_eq!(drawn(&picture, 6, 3), large);

    let shown = surface(5, 3);
    let c = shown.canvas();
    c.set_origin(1, 1);
    c.clip(rect(1, 0, 9, 9));
    picture.draw(c, rect(0, 0, 2, 1));
    picture.draw(c, rect(2, 1, 2, 9));
    let expected = [[0; 5], [0, 0, small[1], 0, 0], [0; 5]].concat();
    let blue: Vec<u32> = pixels(&shown).iter().map(|pixel| pixel & 0xff).collect();
    assert_eq!(blue, expected);
}

#[test]
fn a_part_is_cut_out_and_scaled() {
    let picture = grays(&[&[1, 2, 3, 4], &[5, 10, 20, 8], &[9, 30, 40, 12]]);
    let middle = picture.part((1, 1, 2, 2), 2, 2).expect("a part");
    assert_eq!(drawn(&middle, 2, 2), [10, 20, 30, 40]);
    let one = picture.part((1, 1, 2, 2), 1, 1).expect("a part");
    assert_eq!((one.width, one.height), (1, 1));
    assert_eq!(drawn(&one, 1, 1), [25]);
    for outside in [(3, 0, 2, 1), (0, 2, 1, 2), (-1, 0, 1, 1), (0, 0, 0, 1)] {
        assert!(picture.part(outside, 1, 1).is_none(), "{outside:?}");
    }
    assert!(picture.part((0, 0, 1, 1), 0, 5).is_none());
    assert!(picture.part((0, 0, 1, 1), i32::MAX, i32::MAX).is_none());
}

#[test]
fn icons_fill_a_page_row_by_row() {
    assert!(IconPage::new(0).is_none());
    let mut page = IconPage::new(10).expect("a page");
    assert_eq!(page.place(4), Some((0, 0)));
    assert_eq!(page.place(4), Some((4, 0)));
    assert_eq!(page.place(4), Some((0, 4)));
    assert_eq!(page.place(6), Some((4, 4)));
    assert_eq!(page.place(4), None);
    assert_eq!(page.place(11), None);
}

#[test]
fn icons_are_laid_over_what_is_there() {
    let page = IconPage::new(5).expect("a page");
    // Nothing, white at half, white, and red at a quarter: premultiplied
    // blue, green, red and alpha.
    let icon = [
        [0, 0, 0, 0],
        [128, 128, 128, 128],
        [255, 255, 255, 255],
        [0, 0, 64, 64],
    ];
    page.write((2, 3), 2, &icon.concat());
    let shown = surface(4, 3);
    let c = shown.canvas();
    // Pixels of 0x0000c8.
    c.fill(rect(0, 0, 4, 3), 0xc8_00_00);
    c.set_origin(1, 0);
    assert!(page.draw(c, (2, 3), 2, (0, 1)));
    let under = 0x00_00_c8;
    // 200 × 127 / 255 = 99.6 and 200 × 191 / 255 = 149.8 of the blue stay.
    let half = 0x80_80_00 | (100 + 128);
    let quarter = 0x40_00_00 | 150;
    let expected = [
        [under; 4],
        [under, under, half, under],
        [under, 0xff_ff_ff, quarter, under],
    ];
    assert_eq!(pixels(&shown), expected.concat());

    assert!(!page.draw(c, (4, 3), 2, (0, 0)), "past the page's edge");
    page.write((4, 4), 2, &icon.concat());
    drop(shown);
    assert!(!page.draw(c, (2, 3), 2, (0, 1)), "the surface is gone");
}

/// One entry of LightLine's own .ico file, by its place.
fn own_entry(index: usize) -> &'static [u8] {
    let file: &[u8] = include_bytes!("../../assets/lightline.ico");
    let number = |at: usize| {
        let bytes = file[at..at + 4].try_into().expect("four bytes");
        u32::from_le_bytes(bytes) as usize
    };
    let entry = 6 + index * 16;
    let start = number(entry + 12);
    &file[start..start + number(entry + 8)]
}

#[test]
fn lightlines_mark_is_drawn_at_its_size_and_others() {
    let icon = AppIcon::new(own_entry(2), 32).expect("the 32-pixel entry");
    let (side, rgba) = icon.rgba();
    assert_eq!((side, rgba.len()), (32, 32 * 32 * 4));
    for size in [32, 20] {
        let shown = surface(40, 40);
        icon.draw(shown.canvas(), 3, 4, size);
        assert!(pixels(&shown).iter().any(|pixel| *pixel != 0), "{size}");
        assert_eq!(at(&shown, 3 + size, 4 + size), 0, "{size}");
    }
    // An entry made for another size.
    let (side, _) = AppIcon::new(own_entry(2), 24).expect("an icon").rgba();
    assert_eq!(side, 24);
}

#[test]
fn an_icon_without_a_png_in_it_is_read_too() {
    let mut entry = Vec::new();
    // A BMP's header: its size, 2 by 2 pixels (and as many rows of mask),
    // one plane, 32 bits a pixel, and nothing else that matters.
    for number in [40u32, 2, 4, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        entry.extend(number.to_le_bytes());
    }
    // From the bottom: blue and green, then red and nothing.
    entry.extend([255, 0, 0, 255, 0, 255, 0, 255]);
    entry.extend([0, 0, 255, 255, 0, 0, 0, 0]);
    entry.extend([0; 8]);
    let icon = AppIcon::new(&entry, 2).expect("an icon");
    let shown = surface(2, 2);
    icon.draw(shown.canvas(), 0, 0, 2);
    assert_eq!(pixels(&shown), [0xff_00_00, 0, 0x00_00_ff, 0x00_ff_00]);
    assert_eq!(
        icon.rgba().1[..8],
        [255, 0, 0, 255, 0, 0, 0, 0],
        "not premultiplied"
    );

    for length in 0..entry.len() {
        AppIcon::new(&entry[..length], 2);
    }
}

#[test]
fn radios_and_pills_are_where_they_should_be() {
    let shown = surface(30, 20);
    let c = shown.canvas();
    c.set_origin(2, 0);
    let white = 0xff_ff_ff;
    smooth_radio(c, 8.0, 10.0, 6.0, 1.5, 0x80_80_80, white, Some((2.0, INK)));
    assert_eq!(at(&shown, 10, 10), INK_PIXEL);
    assert_eq!(at(&shown, 9, 9), INK_PIXEL);
    assert_eq!(at(&shown, 13, 10), white, "between the dot and the ring");
    assert_ne!(at(&shown, 4, 10), 0);
    for (x, y) in [(3, 10), (16, 10), (10, 3), (10, 16), (4, 4)] {
        assert_eq!(at(&shown, x, y), 0, "({x}, {y})");
    }

    let shown = surface(30, 20);
    let c = shown.canvas();
    smooth_pill(c, 2.0, 3.0, 20.0, 10.0, INK, None);
    for (x, y) in [(12, 3), (12, 8), (12, 12), (4, 8)] {
        assert_eq!(at(&shown, x, y), INK_PIXEL, "({x}, {y})");
    }
    for (x, y) in [(2, 3), (21, 12), (12, 2), (12, 13), (1, 8), (22, 8)] {
        assert_eq!(at(&shown, x, y), 0, "({x}, {y})");
    }
    smooth_pill(c, 2.0, 3.0, 20.0, 10.0, INK, Some((white, 1.0)));
    assert_eq!(at(&shown, 12, 3), white);
    assert_eq!(at(&shown, 12, 4), INK_PIXEL);
    assert_eq!(at(&shown, 12, 2), 0);
}

#[test]
fn a_desktop_without_animations_says_so() {
    assert!(kde_animations(""));
    assert!(kde_animations("[KDE]\nAnimationDurationFactor=0.5\n"));
    assert!(!kde_animations("[KDE]\nAnimationDurationFactor=0\n"));
    assert!(gtk_animations("[Settings]\ngtk-enable-animations=1\n"));
    assert!(gtk_animations("[Other]\ngtk-enable-animations=0\n"));
    for off in ["0", "false", "False"] {
        let settings = format!("[Settings]\ngtk-enable-animations = {off}\n");
        assert!(!gtk_animations(&settings), "{off}");
    }
}
