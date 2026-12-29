//! Gives the Windows executable its icon. The Mac app gets it from `scripts/bundle-macos.sh`.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=assets/Treeasure.png");
    #[cfg(windows)]
    embed_icon();
}

#[cfg(windows)]
fn embed_icon() {
    use image::codecs::ico::{IcoEncoder, IcoFrame};
    use image::{ExtendedColorType, imageops::FilterType};

    let folder = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let original = image::open("assets/Treeasure.png").unwrap();
    let frames: Vec<_> = [16, 24, 32, 48, 64, 256]
        .map(|size| {
            let image = original.resize_exact(size, size, FilterType::Lanczos3).into_rgba8();
            IcoFrame::as_png(&image, size, size, ExtendedColorType::Rgba8).unwrap()
        })
        .into();
    let file = std::fs::File::create(folder.join("treeasure.ico")).unwrap();
    IcoEncoder::new(file).encode_images(&frames).unwrap();

    // GPUI uses the icon with the number 1 for its windows. The path is relative to the script.
    let script = folder.join("treeasure.rc");
    std::fs::write(&script, "1 ICON \"treeasure.ico\"\n").unwrap();
    embed_resource::compile(&script, embed_resource::NONE).manifest_required().unwrap();
}
