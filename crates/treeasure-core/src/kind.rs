//! Classification of files, by extension and permissions.
//!
//! Each [`Kind`] belongs to a [`Group`] of similar ones.

/// Defines [`Group`] and [`Kind`] from one table, so that the two cannot get out of step.
macro_rules! kinds {
    ($($group:ident $group_label:literal { $($kind:ident $label:literal,)+ })+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum Group {
            $($group,)+
        }

        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum Kind {
            $($($kind,)+)+
        }

        impl Group {
            pub const ALL: &[Group] = &[$(Group::$group,)+];

            pub fn label(self) -> &'static str {
                match self {
                    $(Group::$group => $group_label,)+
                }
            }

            /// The kinds of this group, in the order they are defined in.
            pub fn kinds(self) -> &'static [Kind] {
                match self {
                    $(Group::$group => &[$(Kind::$kind,)+],)+
                }
            }
        }

        impl Kind {
            pub const ALL: &[Kind] = &[$($(Kind::$kind,)+)+];
            pub const COUNT: usize = Kind::ALL.len();

            pub fn label(self) -> &'static str {
                match self {
                    $($(Kind::$kind => $label,)+)+
                }
            }

            pub fn group(self) -> Group {
                match self {
                    $($(Kind::$kind => Group::$group,)+)+
                }
            }
        }
    };
}

kinds! {
    DiskImages "Disk images" {
        DiskImage "Disk images",
        VirtualDisk "Virtual machines",
        Installer "Installers",
    }
    Archives "Archives" {
        Archive "Archives",
        Compressed "Compressed files",
        Package "Software packages",
    }
    Documents "Documents" {
        Pdf "PDFs",
        TextDocument "Text documents",
        Spreadsheet "Spreadsheets",
        Presentation "Presentations",
        PlainText "Plain text",
        Font "Fonts",
    }
    Data "Data" {
        GameData "Game data",
        Structured "Structured data",
        Database "Databases",
        Model "Machine learning",
        GitData "Git data",
        Log "Logs",
        Localization "Translations",
        RawData "Raw data",
    }
    Images "Images" {
        Photo "Photos",
        Graphic "Graphics",
        CameraRaw "Camera raw",
        Vector "Vector graphics",
        Design "Design projects",
        Icon "Icons and assets",
        Scene "3D and textures",
    }
    Binaries "Apps and binaries" {
        Executable "Programs",
        Library "Libraries",
        BuildProduct "Build products",
        Bytecode "Bytecode",
        Interface "Interface files",
    }
    Video "Video" {
        QuickTime "QuickTime",
        Mpeg4 "MPEG-4",
        WebVideo "Matroska and WebM",
        CameraVideo "Camera video",
        LegacyVideo "Older video",
    }
    Code "Code" {
        NativeCode "Native code",
        ManagedCode "Java and .NET",
        Script "Scripts",
        WebCode "JavaScript",
        Markup "HTML and CSS",
        SourceMap "Source maps",
    }
    Audio "Audio" {
        Music "Compressed audio",
        LosslessAudio "Lossless audio",
        AudioProject "Music production",
    }
    Temporary "Caches and temporary" {
        HashNamed "Content stores",
        Cache "Caches",
        Partial "Partial downloads",
        Backup "Backups",
    }
    Other "Other" {
        Unknown "Unknown",
        NoExtension "No extension",
    }
}

/// Names of at least this many hex digits come from stores that name files by their hash, such as
/// Git objects and download caches.
const MIN_HASH_LENGTH: usize = 30;

impl Kind {
    /// Classifies a file. Programs usually have no extension on macOS, and are recognised by being
    /// executable.
    pub fn of_file(name: &str, executable: bool) -> Kind {
        let name = without_shard(name);
        match extension(name) {
            // Extensions are short; anything longer is part of the name. This also bounds the
            // buffer.
            Some(extension) if extension.len() <= 12 => {
                let mut buffer = [0u8; 12];
                let lower = &mut buffer[..extension.len()];
                lower.copy_from_slice(extension.as_bytes());
                lower.make_ascii_lowercase();
                Self::from_lowercase_extension(lower)
            }
            _ if name.starts_with("dyld_") => Kind::Library,
            _ if is_hash(name) => Kind::HashNamed,
            _ if executable => Kind::Executable,
            _ => Kind::NoExtension,
        }
    }

    fn from_lowercase_extension(extension: &[u8]) -> Kind {
        match extension {
            b"dmg" | b"iso" | b"img" | b"sparseimage" | b"toast" => Kind::DiskImage,
            b"qcow2" | b"vmdk" | b"vdi" | b"vhd" | b"vhdx" | b"utm" | b"hdd" | b"vmem" | b"ova" => {
                Kind::VirtualDisk
            }
            b"pkg" | b"mpkg" | b"msi" | b"deb" | b"rpm" | b"xip" | b"ipsw" | b"appimage"
            | b"flatpak" => Kind::Installer,

            b"zip" | b"7z" | b"rar" | b"tar" | b"tgz" | b"tbz" | b"tbz2" | b"txz" | b"cab"
            | b"aar" | b"cpio" | b"xar" | b"sit" | b"rpa" => Kind::Archive,
            b"gz" | b"bz2" | b"xz" | b"zst" | b"lz4" | b"lzma" | b"lzfse" | b"br" | b"z" => {
                Kind::Compressed
            }
            b"jar" | b"war" | b"apk" | b"aab" | b"ipa" | b"crate" | b"whl" | b"gem" | b"conda"
            | b"nupkg" | b"asar" | b"pak" | b"egg" | b"vsix" | b"jmod" | b"xpi" | b"crx" => {
                Kind::Package
            }

            b"pdf" | b"ps" | b"djvu" => Kind::Pdf,
            b"doc" | b"docx" | b"pages" | b"rtf" | b"odt" | b"epub" | b"mobi" | b"azw3" => {
                Kind::TextDocument
            }
            b"xls" | b"xlsx" | b"numbers" | b"ods" | b"csv" | b"tsv" => Kind::Spreadsheet,
            b"ppt" | b"pptx" | b"key" | b"odp" => Kind::Presentation,
            b"txt" | b"md" | b"markdown" | b"rst" | b"adoc" | b"tex" | b"bib" | b"org"
            | b"info" => Kind::PlainText,
            b"ttf" | b"otf" | b"ttc" | b"woff" | b"woff2" | b"eot" | b"dfont" | b"pfb" => {
                Kind::Font
            }

            b"vpk" | b"bsp" | b"ucas" | b"utoc" | b"uasset" | b"uexp" | b"ubulk" | b"umap"
            | b"unity3d" | b"assetbundle" | b"wad" | b"bsa" | b"ba2" | b"pck" | b"sav" => {
                Kind::GameData
            }
            b"json" | b"jsonl" | b"ndjson" | b"json5" | b"xml" | b"yaml" | b"yml" | b"toml"
            | b"plist" | b"ini" | b"conf" | b"cfg" | b"lock" | b"proto" | b"pbxproj"
            | b"parquet" | b"arrow" | b"avro" | b"properties" | b"pb" => Kind::Structured,
            b"db" | b"sqlite" | b"sqlite3" | b"db-wal" | b"db-shm" | b"sqlite-wal"
            | b"sqlite-shm" | b"realm" | b"ldb" | b"sst" | b"wal" | b"mdb" | b"accdb" | b"wt"
            | b"storedata" | b"frm" | b"ibd" | b"rdb" | b"storagedata" | b"storage_i"
            | b"values" | b"indexarrays" => Kind::Database,
            b"safetensors" | b"gguf" | b"ggml" | b"pt" | b"pth" | b"onnx" | b"ckpt" | b"tflite"
            | b"mlmodel" | b"weights" | b"nnet" | b"npy" | b"npz" | b"h5" | b"pkl"
            | b"traineddata" | b"bnnsir" | b"hwx" | b"mil" | b"lstm" | b"keras" | b"tfrecord" => {
                Kind::Model
            }
            b"pack" | b"idx" | b"rev" | b"bundle" => Kind::GitData,
            b"log" | b"tracev3" | b"crash" | b"ips" | b"asl" | b"diag" | b"trace" | b"out" => {
                Kind::Log
            }
            b"strings" | b"stringsdict" | b"xcstrings" | b"loctable" | b"mo" | b"po" | b"qm"
            | b"xliff" | b"lproj" | b"dic" => Kind::Localization,
            b"bin" | b"dat" | b"data" | b"raw" | b"mca" | b"blob" | b"assets" | b"ress"
            | b"rsrc" | b"fst" | b"trie" => Kind::RawData,

            b"jpg" | b"jpeg" | b"heic" | b"heif" | b"webp" | b"avif" | b"jxl" | b"jp2" => {
                Kind::Photo
            }
            b"png" | b"gif" | b"tif" | b"tiff" | b"bmp" | b"tga" | b"ppm" | b"apng"
            | b"cpbitmap" => Kind::Graphic,
            b"cr2" | b"cr3" | b"nef" | b"arw" | b"dng" | b"raf" | b"orf" | b"rw2" | b"pef" => {
                Kind::CameraRaw
            }
            b"svg" | b"cdr" | b"eps" | b"ai" | b"svgz" => Kind::Vector,
            b"psd" | b"psb" | b"xcf" | b"sketch" | b"fig" | b"indd" | b"afphoto" | b"afdesign"
            | b"procreate" | b"kra" | b"xd" => Kind::Design,
            b"icns" | b"ico" | b"car" | b"cur" | b"icondatapack" => Kind::Icon,
            b"blend" | b"obj" | b"fbx" | b"glb" | b"gltf" | b"usdz" | b"usd" | b"usdc" | b"stl"
            | b"3mf" | b"step" | b"dae" | b"exr" | b"hdr" | b"ktx" | b"dds" | b"cube" | b"scn"
            | b"reality" | b"abc" => Kind::Scene,

            b"exe" | b"com" | b"app" | b"efi" | b"elf" | b"kext" => Kind::Executable,
            b"dylib" | b"so" | b"a" | b"dll" | b"lib" | b"node" | b"tbd" | b"jnilib" | b"sys"
            | b"dyldlinkedit" | b"dylddata" => Kind::Library,
            b"o" | b"rlib" | b"rmeta" | b"pdb" | b"swiftmodule" | b"swiftdoc"
            | b"swiftinterface" | b"bc" | b"ll" | b"pch" | b"pcm" | b"d" | b"dwo" | b"gch"
            | b"ilk" | b"sym" | b"symbols" | b"timestamp" | b"xcbuild" => Kind::BuildProduct,
            b"class" | b"pyc" | b"pyo" | b"wasm" | b"metallib" | b"jsa" | b"dex" | b"beam"
            | b"elc" | b"rpyc" | b"spv" | b"odex" => Kind::Bytecode,
            b"nib" | b"xib" | b"storyboard" | b"mom" | b"omo" | b"qml" | b"caar" => Kind::Interface,

            b"mov" | b"qt" => Kind::QuickTime,
            b"mp4" | b"m4v" => Kind::Mpeg4,
            b"mkv" | b"webm" | b"ogv" => Kind::WebVideo,
            b"mts" | b"m2ts" | b"mxf" | b"braw" | b"r3d" | b"prores" | b"insv" => Kind::CameraVideo,
            b"avi" | b"wmv" | b"flv" | b"mpg" | b"mpeg" | b"3gp" | b"vob" | b"asf" => {
                Kind::LegacyVideo
            }

            b"rs" | b"c" | b"h" | b"cpp" | b"hpp" | b"cc" | b"hh" | b"cxx" | b"hxx" | b"inc"
            | b"m" | b"mm" | b"swift" | b"go" | b"zig" | b"s" | b"asm" | b"metal" | b"wgsl"
            | b"glsl" | b"hlsl" | b"cu" | b"f90" | b"hs" | b"ml" | b"cmake" | b"td" => {
                Kind::NativeCode
            }
            b"java" | b"kt" | b"kts" | b"scala" | b"groovy" | b"gradle" | b"clj" | b"cs"
            | b"fs" | b"vb" | b"dart" => Kind::ManagedCode,
            b"py" | b"pyi" | b"pyx" | b"ipynb" | b"rb" | b"ri" | b"php" | b"pl" | b"pm"
            | b"lua" | b"sh" | b"bash" | b"zsh" | b"fish" | b"ps1" | b"bat" | b"tcl" | b"r"
            | b"jl" | b"ex" | b"exs" | b"el" | b"vim" | b"sql" => Kind::Script,
            b"js" | b"mjs" | b"cjs" | b"jsx" | b"ts" | b"tsx" | b"cts" | b"vue" | b"svelte"
            | b"astro" => Kind::WebCode,
            b"html" | b"htm" | b"xhtml" | b"css" | b"scss" | b"sass" | b"less" => Kind::Markup,
            b"map" => Kind::SourceMap,

            b"mp3" | b"m4a" | b"aac" | b"ogg" | b"opus" | b"wma" | b"m4b" | b"m4r" | b"ac3" => {
                Kind::Music
            }
            b"wav" | b"flac" | b"aiff" | b"aif" | b"alac" | b"ape" | b"dsf" => Kind::LosslessAudio,
            b"caf" | b"mid" | b"midi" | b"logicx" | b"band" | b"als" | b"flp" | b"sf2"
            | b"loopdata" | b"aupreset" => Kind::AudioProject,

            b"cache" | b"tmp" | b"temp" | b"swp" | b"dmp" | b"hprof" | b"pid" => Kind::Cache,
            b"part" | b"partial" | b"download" | b"crdownload" | b"incomplete" => Kind::Partial,
            b"bak" | b"old" | b"orig" | b"backup" => Kind::Backup,

            _ => Kind::Unknown,
        }
    }
}

/// The extension that tells the type, skipping version numbers as in `libz.so.1.2`.
fn extension(name: &str) -> Option<&str> {
    let mut rest = name;
    loop {
        let (stem, extension) = rest.rsplit_once('.')?;
        if stem.is_empty() || extension.is_empty() {
            return None;
        }
        if !extension.bytes().all(|byte| byte.is_ascii_digit()) {
            return Some(extension);
        }
        rest = stem;
    }
}

/// Removes the number of a part, as in `train.tfrecord-00000-of-00016`.
fn without_shard(name: &str) -> &str {
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let split = || {
        let (rest, count) = name.rsplit_once("-of-")?;
        let (stem, index) = rest.rsplit_once('-')?;
        (is_number(count) && is_number(index)).then_some(stem)
    };
    split().unwrap_or(name)
}

fn is_hash(name: &str) -> bool {
    let name = name.strip_prefix("sha256-").unwrap_or(name);
    name.len() >= MIN_HASH_LENGTH && name.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(name: &str) -> Kind {
        Kind::of_file(name, false)
    }

    #[test]
    fn classifies_by_extension_ignoring_case() {
        assert_eq!(kind("Holiday.MOV"), Kind::QuickTime);
        assert_eq!(kind("backup.tar.gz"), Kind::Compressed);
        assert_eq!(kind("Installer.dmg"), Kind::DiskImage);
    }

    #[test]
    fn looks_past_version_numbers() {
        assert_eq!(kind("libssl.so.1.1"), Kind::Library);
        assert_eq!(kind("system.log.0"), Kind::Log);
        assert_eq!(Kind::of_file("python3.11", true), Kind::Executable);
    }

    #[test]
    fn recognises_files_without_an_extension() {
        assert_eq!(Kind::of_file("clang", true), Kind::Executable);
        assert_eq!(kind("8f14e45fceea167a5a36dedd4bea2543a1b2c3"), Kind::HashNamed);
        assert_eq!(kind(&format!("sha256-{}", "a1".repeat(32))), Kind::HashNamed);
        assert_eq!(kind("dyld_shared_cache_arm64e.01"), Kind::Library);
        assert_eq!(Kind::of_file("setup.py", true), Kind::Script);
    }

    #[test]
    fn looks_past_the_numbers_of_parts() {
        assert_eq!(kind("cassava-train.tfrecord-00000-of-00016"), Kind::Model);
        assert_eq!(kind("variables.data-00000-of-00001"), Kind::RawData);
        assert_eq!(kind("best-of-2020.mp3"), Kind::Music);
    }

    #[test]
    fn unrecognisable_names_are_other() {
        for name in ["Makefile", ".png", "trailing.", "x.averyveryverylongone", "ü.é"] {
            assert_eq!(kind(name).group(), Group::Other, "{name}");
        }
    }

    #[test]
    fn every_kind_is_listed_by_its_group() {
        let listed: Vec<_> = Group::ALL.iter().flat_map(|group| group.kinds()).collect();
        assert_eq!(listed, Kind::ALL.iter().collect::<Vec<_>>());
        assert!(Kind::ALL.iter().all(|kind| kind.group().kinds().contains(kind)));
        // Totals are kept in arrays indexed by kind.
        assert!(Kind::ALL.iter().enumerate().all(|(index, kind)| *kind as usize == index));
    }
}
