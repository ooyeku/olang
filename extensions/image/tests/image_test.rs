//! The image module called as olang calls it.

use olang_ext::prelude::*;
use olang_image::Image;

fn call(name: &str, args: Vec<ExtValue>) -> Result<ExtValue, Raise> {
    let m = olang_image::module();
    let f = m.find(name).unwrap_or_else(|| panic!("no image.{name}"));
    let full: &'static str = Box::leak(format!("image.{name}").into_boxed_str());
    (f.call)(&Ctx::for_test(full), &Args::new(full, f.params, &args))
}

fn img(v: &ExtValue) -> &Image {
    match v {
        ExtValue::Object(o) => o.downcast_ref::<Image>().unwrap(),
        other => panic!("{other:?}"),
    }
}

fn ok(v: ExtValue) -> ExtValue {
    match v {
        ExtValue::Ok(x) => *x,
        other => panic!("{other:?}"),
    }
}

use ExtValue::*;

fn red(w: i64, h: i64) -> ExtValue {
    call(
        "new",
        vec![
            Int(w),
            Int(h),
            List(vec![Int(255), Int(0), Int(0), Int(255)]),
        ],
    )
    .unwrap()
}

#[test]
fn the_module_is_well_formed_and_says_what_touches_files() {
    let m = olang_image::module();
    m.validate().unwrap();
    assert_eq!(m.types, ["Image"]);
    let caps = |f: &str| m.caps_of(m.find(f).unwrap());
    assert_eq!(caps("open"), [Cap::FsRead]);
    assert_eq!(caps("save"), [Cap::FsWrite]);
    assert!(caps("resize").is_empty() && caps("decode").is_empty());
    assert_eq!(m.find("new").unwrap().required(), 2);
    assert_eq!(
        m.find("encode").unwrap().params,
        ["img", "format", "quality?"]
    );
}

#[test]
fn new_resize_thumbnail_crop_rotate_and_pixels() {
    let a = red(40, 20);
    assert_eq!(img(&a).pixels.dimensions(), (40, 20));
    assert_eq!(
        call("pixel", vec![a.clone(), Int(0), Int(0)]).unwrap(),
        List(vec![Int(255), Int(0), Int(0), Int(255)])
    );
    let r = call("resize", vec![a.clone(), Int(10), Int(10)]).unwrap();
    assert_eq!(img(&r).pixels.dimensions(), (10, 10));
    // a thumbnail keeps the shape and never grows
    let t = call("thumbnail", vec![a.clone(), Int(10), Int(10)]).unwrap();
    assert_eq!(img(&t).pixels.dimensions(), (10, 5));
    let t = call("thumbnail", vec![a.clone(), Int(400), Int(400)]).unwrap();
    assert_eq!(img(&t).pixels.dimensions(), (40, 20));
    let c = call("crop", vec![a.clone(), Int(5), Int(5), Int(10), Int(5)]).unwrap();
    assert_eq!(img(&c).pixels.dimensions(), (10, 5));
    let q = call("rotate", vec![a.clone(), Int(90)]).unwrap();
    assert_eq!(img(&q).pixels.dimensions(), (20, 40));
    let g = call("grayscale", vec![a.clone()]).unwrap();
    assert_eq!(
        call("pixel", vec![g, Int(1), Int(1)]).unwrap(),
        List(vec![Int(76), Int(76), Int(76), Int(255)])
    );
    // transparent black when no colour is given
    let blank = call("new", vec![Int(2), Int(2)]).unwrap();
    assert_eq!(
        call("pixel", vec![blank, Int(1), Int(1)]).unwrap(),
        List(vec![Int(0), Int(0), Int(0), Int(0)])
    );
}

#[test]
fn png_round_trips_exactly_and_jpeg_decodes() {
    let a = red(8, 8);
    let png = call("encode", vec![a.clone(), Str("png".into())]).unwrap();
    let back = ok(call("decode", vec![png]).unwrap());
    assert!(img(&back).pixels.as_raw() == img(&a).pixels.as_raw());
    let jpg = call("encode", vec![a.clone(), Str("jpeg".into()), Int(90)]).unwrap();
    let back = ok(call("decode", vec![jpg]).unwrap());
    assert_eq!(img(&back).pixels.dimensions(), (8, 8));
    // not an image: an Err the program handles
    assert!(matches!(
        call("decode", vec![ExtValue::Bytes(vec![1, 2, 3])]).unwrap(),
        ExtValue::Err(_)
    ));
}

#[test]
fn files_save_by_their_extension_and_open_again() {
    let dir = std::env::temp_dir().join(format!("olang-image-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("red.png").to_string_lossy().to_string();
    let a = red(3, 2);
    assert_eq!(
        call("save", vec![a.clone(), Str(path.clone())]).unwrap(),
        Ok(Box::new(Unit))
    );
    let back = ok(call("open", vec![Str(path.clone())]).unwrap());
    assert!(img(&back).pixels.as_raw() == img(&a).pixels.as_raw());
    // a missing file is an Err; a name with no format raises
    assert!(matches!(
        call(
            "open",
            vec![Str(dir.join("none.png").to_string_lossy().into())]
        )
        .unwrap(),
        ExtValue::Err(_)
    ));
    let e = call(
        "save",
        vec![a, Str(dir.join("x.gif").to_string_lossy().into())],
    )
    .unwrap_err();
    assert!(e.message().contains("cannot tell the format"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_wrong_argument_raises_saying_what_is_allowed() {
    let a = red(4, 4);
    let e = call("resize", vec![a.clone(), Int(0), Int(4)]).unwrap_err();
    assert_eq!(e.message(), "width must be 1 to 65536, got 0");
    let e = call("crop", vec![a.clone(), Int(2), Int(2), Int(4), Int(4)]).unwrap_err();
    assert!(e.message().contains("outside the 4x4 image"), "{e}");
    let e = call("rotate", vec![a.clone(), Int(45)]).unwrap_err();
    assert!(e.message().contains("90, 180 or 270"));
    let e = call("encode", vec![a.clone(), Str("gif".into())]).unwrap_err();
    assert!(e.message().contains("\"png\" or \"jpeg\""));
    let e = call("encode", vec![a.clone(), Str("png".into()), Int(80)]).unwrap_err();
    assert!(e.message().contains("PNG is lossless"));
    let e = call("new", vec![Int(1), Int(1), List(vec![Int(300)])]).unwrap_err();
    assert!(e.message().contains("[r, g, b, a]"));
    let e = call("resize", vec![Int(1), Int(4), Int(4)]).unwrap_err();
    assert_eq!(e.message(), "image.resize: img must be an Image, got Int");
}
