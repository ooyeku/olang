# olang-image

Open, resize, crop and save PNG and JPEG images from olang. A Rust
extension written on `olang-ext`'s public API, and the worked example of
one: [docs/extensions.md](../../docs/extensions.md).

```toml
# olang.toml
[extensions]
olang-image = "1.1"
```

```olang
let img = unwrap(image.open("photo.jpg"))
println(img)                       // Image(4032x3024)
let small = img.thumbnail(320, 320)
unwrap(small.save("thumb.png"))
```

`image.open` needs `fs` at read level and `image.save` needs `fs`;
everything else is pure.
