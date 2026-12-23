use image::{GenericImageView, Rgb, RgbImage, Rgba, RgbaImage};
use nightjar_core::console::pictures::Choice;
use nightjar_policy::game_info::job::Keys;

use super::*;

/// Answers every request with one picture, and notes them.
struct Pictures {
    picture: Vec<u8>,
    asked: Mutex<Vec<Request>>,
}

impl Http for Pictures {
    fn send(&self, request: &Request) -> Answer {
        self.asked.lock().unwrap().push(request.clone());
        Answer {
            status: 200,
            retry_after: Some(3),
            body: self.picture.clone(),
        }
    }
}

fn saved(picture: impl Into<DynamicImage>, format: ImageFormat) -> Vec<u8> {
    let mut file = Cursor::new(Vec::new());
    picture.into().write_to(&mut file, format).unwrap();
    file.into_inner()
}

fn kept(file: &[u8]) -> DynamicImage {
    image::load_from_memory(&kept_form(file).expect("a picture")).unwrap()
}

/// Red where `red` says so, and blue.
fn two_colours(width: u32, height: u32, red: impl Fn(u32, u32) -> bool) -> RgbImage {
    let (warm, cold) = (Rgb([220, 20, 20]), Rgb([20, 20, 220]));
    RgbImage::from_fn(width, height, |x, y| if red(x, y) { warm } else { cold })
}

fn is_red(picture: &DynamicImage, x: u32, y: u32) -> bool {
    let Rgba([r, _, b, _]) = picture.get_pixel(x, y);
    assert!(r.abs_diff(b) > 100, "{r} {b} at {x}, {y}");
    r > b
}

/// A photo as a phone writes it: held upright, saved lying on its side, with the place it was taken.
fn photo() -> Vec<u8> {
    let lying = saved(two_colours(1600, 1200, |x, _| x < 800), ImageFormat::Jpeg);
    let mut data = b"Exif\0\0II*\0\x08\0\0\0".to_vec();
    // One entry, the orientation: 6, a quarter turn to the right.
    data.extend(b"\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0");
    data.extend(b"GPS 52.5200 13.4050");
    let length = (data.len() as u16 + 2).to_be_bytes();
    [&lying[..2], b"\xff\xe1", &length, &data, &lying[2..]].concat()
}

#[test]
fn a_photo_is_kept_upright_at_a_covers_size_and_without_its_place() {
    let photo = photo();
    assert!(photo.windows(3).any(|w| w == b"GPS"));
    let file = kept_form(&photo).unwrap();
    assert!(!file.windows(3).any(|w| w == b"GPS"));
    assert!(!file.windows(4).any(|w| w == b"Exif"));
    let picture = image::load_from_memory(&file).unwrap();
    assert_eq!(picture.dimensions(), (675, 900));
    // What was on the left is on top.
    assert!(is_red(&picture, 337, 100) && !is_red(&picture, 337, 800));
}

#[test]
fn a_picture_is_never_made_larger_and_a_long_one_keeps_its_middle() {
    let small = two_colours(100, 150, |_, y| y < 75);
    assert_eq!(
        kept(&saved(small, ImageFormat::Png)).dimensions(),
        (100, 150)
    );
    let long = two_colours(6000, 600, |x, _| x.abs_diff(3000) < 500);
    let picture = kept(&saved(long, ImageFormat::Png));
    assert_eq!(picture.dimensions(), (1200, 600));
    assert!(is_red(&picture, 600, 300) && !is_red(&picture, 20, 300));
    // Far larger than it is kept.
    let large = two_colours(3000, 4500, |_, y| y < 2250);
    let picture = kept(&saved(large, ImageFormat::Bmp));
    assert_eq!(picture.dimensions(), (600, 900));
    assert!(is_red(&picture, 300, 200) && !is_red(&picture, 300, 700));
}

#[test]
fn a_picture_one_can_see_through_stays_so() {
    let clear = RgbaImage::from_fn(60, 90, |x, _| {
        Rgba([20, 200, 20, if x < 30 { 0 } else { 255 }])
    });
    let file = kept_form(&saved(clear, ImageFormat::Png)).unwrap();
    assert_eq!(image::guess_format(&file).unwrap(), ImageFormat::Png);
    let picture = image::load_from_memory(&file).unwrap();
    assert_eq!(picture.get_pixel(5, 45).0[3], 0);
    let solid = RgbaImage::from_pixel(60, 90, Rgba([20, 200, 20, 255]));
    let file = kept_form(&saved(solid, ImageFormat::Png)).unwrap();
    assert_eq!(image::guess_format(&file).unwrap(), ImageFormat::Jpeg);
}

#[test]
fn what_is_no_picture_is_refused() {
    assert_eq!(kept_form(b""), None);
    assert_eq!(kept_form(b"<html>Not found</html>"), None);
    let cut = photo();
    assert_eq!(kept_form(&cut[..60]), None);
    // A header that asks for more than anybody's photo has.
    let mut huge = saved(RgbImage::new(4, 4), ImageFormat::Bmp);
    huge[18..22].copy_from_slice(&30_000u32.to_le_bytes());
    huge[22..26].copy_from_slice(&30_000u32.to_le_bytes());
    assert_eq!(kept_form(&huge), None);
}

#[test]
fn a_picture_that_would_fill_the_memory_is_not_read() {
    // A PNG that says it is 20,000 pixels wide, with that header's checksum. A file of a few MB can be
    // one, when it is mostly of one colour. Read, the first takes 1.02 GB, the second 1.2 GB.
    let wide = |height: u32, checksum: [u8; 4]| {
        let mut file = saved(RgbImage::new(4, 4), ImageFormat::Png);
        file[16..20].copy_from_slice(&20_000u32.to_be_bytes());
        file[20..24].copy_from_slice(&height.to_be_bytes());
        file[29..33].copy_from_slice(&checksum);
        file
    };
    assert!(opened(&wide(17_000, [0x48, 0xb9, 0x33, 0x1b])).is_some());
    assert!(opened(&wide(20_000, [0x6c, 0x12, 0xd1, 0x6e])).is_none());
}

#[test]
fn a_copy_made_for_nightjar_goes_once_it_is_read_and_the_players_file_stays() {
    let dir = folder("copy");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("photo.jpg");
    std::fs::write(&file, photo()).unwrap();
    assert_eq!(read(&file, false), Some(photo()));
    assert!(file.exists());
    assert_eq!(read(&file, true), Some(photo()));
    assert!(!file.exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn covers_come_from_steamgriddb_alone_and_never_with_the_key() {
    let dir = folder("picker");
    let keys = Keys {
        steamgriddb: "the-players-key".into(),
        ..Keys::default()
    };
    let picture = saved(RgbImage::new(300, 450), ImageFormat::Png);
    let http = Arc::new(Pictures {
        picture: picture.clone(),
        asked: Mutex::default(),
    });
    let info = Arc::new(GameInfo::new(&dir, keys, Box::new(Nobody)));
    let picker = Picker::new(info, http.clone());
    assert_eq!(picker.key(), "the-players-key");

    let cover = "https://cdn2.steamgriddb.com/thumb/a.png";
    for _ in 0..2 {
        assert_eq!(picker.small(cover, 100).unwrap().size, [100, 150]);
    }
    assert_eq!(fetch(&*http, cover), Some(picture));
    for elsewhere in [
        "http://cdn2.steamgriddb.com/thumb/a.png",
        "https://steamgriddb.com.example.org/thumb/a.png",
        "https://192.0.2.7/thumb/a.png",
    ] {
        assert!(picker.small(elsewhere, 100).is_none(), "{elsewhere}");
        assert_eq!(fetch(&*http, elsewhere), None, "{elsewhere}");
    }
    let asked = http.asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "a small copy is loaded once");
    for request in asked.iter() {
        assert_eq!((&*request.method, &*request.url), ("GET", cover));
        assert!(request.headers.is_empty() && request.body.is_none());
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Nothing is looked up here.
struct Nobody;

impl Http for Nobody {
    fn send(&self, _: &Request) -> Answer {
        panic!("a lookup")
    }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nightjar-pictures-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn a_choice_counts_for_every_copy_and_a_window_that_writes_nothing_keeps_none() {
    let dir = folder("choose");
    let store = Store::at(dir.clone()).unwrap();
    let mut hosts = Hosts::without_discovery(Vec::new(), Arc::new(|| {}));
    let copy = |host: &str| PcApp {
        host: host.into(),
        app_id: 7,
        ..PcApp::default()
    };
    let copies = vec![copy("den"), copy("desk")];
    let picture = saved(RgbImage::new(4, 6), ImageFormat::Png);
    choose(&mut hosts, &store, copies.clone(), Some(&picture)).unwrap();
    let pictures = ChosenPictures::open(&dir);
    let Some(Choice::Picture(name)) = pictures.of(&copies[0]) else {
        panic!("no picture");
    };
    assert_eq!(std::fs::read(pictures.path(&name)).unwrap(), picture);
    assert_eq!(pictures.of(&copies[1]), Some(Choice::Picture(name)));

    let reader = Store::at(dir.clone()).unwrap().read_only();
    assert!(choose(&mut hosts, &reader, copies.clone(), None).is_err());
    assert_eq!(pictures.list().len(), 2);
    choose(&mut hosts, &store, copies.clone(), None).unwrap();
    assert_eq!(pictures.of(&copies[1]), Some(Choice::OwnTile));
    let _ = std::fs::remove_dir_all(dir);
}

/// Its dialog was closed and opened for another game while the system's file dialog stood there.
#[test]
fn a_file_dialog_left_open_answers_the_question_asked_last() {
    let mut choosing = Choosing::new();
    let app = |app_id| PcApp {
        host: "pc".into(),
        app_id,
        ..PcApp::default()
    };
    let (answer, dialog) = channel();
    choosing.ask_file(1, vec![app(5)], || dialog);
    assert!(choosing.file_answer().is_none(), "nobody chose yet");
    choosing.ask_file(2, vec![app(6)], || unreachable!("one is open"));
    answer.send(Ok(Some("cover.png".into()))).unwrap();
    let picked = Ok(Some(PathBuf::from("cover.png")));
    assert_eq!(choosing.file_answer(), Some((2, vec![app(6)], picked)));
    assert!(choosing.file_answer().is_none());

    // One that goes away without a word.
    choosing.ask_file(3, vec![app(5)], || channel().1);
    assert_eq!(choosing.file_answer(), Some((3, vec![app(5)], Ok(None))));
}
