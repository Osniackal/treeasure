//! Coarse classification of files by extension.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Kind {
    Video,
    Image,
    Audio,
    Archive,
    DiskImage,
    Document,
    Code,
    Binary,
    Data,
    Other,
}

impl Kind {
    pub const ALL: [Kind; 10] = [
        Kind::Video,
        Kind::Image,
        Kind::Audio,
        Kind::Archive,
        Kind::DiskImage,
        Kind::Document,
        Kind::Code,
        Kind::Binary,
        Kind::Data,
        Kind::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Video => "Video",
            Kind::Image => "Images",
            Kind::Audio => "Audio",
            Kind::Archive => "Archives",
            Kind::DiskImage => "Disk images",
            Kind::Document => "Documents",
            Kind::Code => "Code",
            Kind::Binary => "Binaries",
            Kind::Data => "Data",
            Kind::Other => "Other",
        }
    }

    pub fn from_name(name: &str) -> Kind {
        let Some((stem, extension)) = name.rsplit_once('.') else {
            return Kind::Other;
        };
        // Extensions are short; anything longer is part of the name. This also bounds the buffer.
        let mut buffer = [0u8; 12];
        if stem.is_empty() || extension.is_empty() || extension.len() > buffer.len() {
            return Kind::Other;
        }
        let lower = &mut buffer[..extension.len()];
        lower.copy_from_slice(extension.as_bytes());
        lower.make_ascii_lowercase();
        Self::from_lowercase_extension(lower)
    }

    fn from_lowercase_extension(extension: &[u8]) -> Kind {
        match extension {
            b"mp4" | b"mov" | b"mkv" | b"avi" | b"webm" | b"m4v" | b"mpg" | b"mpeg" | b"wmv"
            | b"flv" | b"prores" | b"mts" | b"m2ts" => Kind::Video,
            b"jpg" | b"jpeg" | b"png" | b"gif" | b"heic" | b"heif" | b"webp" | b"tif" | b"tiff"
            | b"bmp" | b"svg" | b"raw" | b"cr2" | b"cr3" | b"nef" | b"arw" | b"dng" | b"psd"
            | b"icns" | b"ico" | b"ai" | b"xcf" | b"car" => Kind::Image,
            b"mp3" | b"m4a" | b"wav" | b"flac" | b"aac" | b"ogg" | b"opus" | b"aiff" | b"aif"
            | b"caf" | b"mid" => Kind::Audio,
            b"zip" | b"gz" | b"tgz" | b"bz2" | b"xz" | b"zst" | b"7z" | b"rar" | b"tar"
            | b"jar" | b"war" | b"apk" | b"ipa" | b"xip" | b"lz4" | b"crate" | b"whl" | b"aar" => {
                Kind::Archive
            }
            b"dmg" | b"iso" | b"img" | b"pkg" | b"sparseimage" | b"qcow2" | b"vmdk" | b"vdi"
            | b"vhd" | b"vhdx" | b"utm" => Kind::DiskImage,
            b"pdf" | b"doc" | b"docx" | b"xls" | b"xlsx" | b"ppt" | b"pptx" | b"pages"
            | b"numbers" | b"key" | b"txt" | b"md" | b"rtf" | b"epub" | b"odt" | b"tex" => {
                Kind::Document
            }
            b"rs" | b"c" | b"h" | b"cpp" | b"hpp" | b"cc" | b"m" | b"mm" | b"swift" | b"java"
            | b"kt" | b"kts" | b"py" | b"js" | b"mjs" | b"cjs" | b"jsx" | b"ts" | b"tsx"
            | b"go" | b"rb" | b"php" | b"cs" | b"html" | b"css" | b"scss" | b"sh" | b"lua"
            | b"vue" | b"map" | b"dart" => Kind::Code,
            b"dylib" | b"so" | b"a" | b"o" | b"rlib" | b"rmeta" | b"exe" | b"dll" | b"class"
            | b"wasm" | b"node" | b"pyc" | b"lib" | b"pdb" | b"metallib" | b"swiftmodule" => {
                Kind::Binary
            }
            b"json" | b"xml" | b"yaml" | b"yml" | b"toml" | b"csv" | b"plist" | b"db"
            | b"sqlite" | b"sqlite3" | b"log" | b"bin" | b"dat" | b"pack" | b"idx" | b"parquet"
            | b"mca" | b"safetensors" | b"gguf" | b"pt" | b"onnx" | b"realm" | b"ldb" | b"wal" => {
                Kind::Data
            }
            _ => Kind::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_by_extension_ignoring_case() {
        assert_eq!(Kind::from_name("Holiday.MOV"), Kind::Video);
        assert_eq!(Kind::from_name("backup.tar.gz"), Kind::Archive);
        assert_eq!(Kind::from_name("Installer.dmg"), Kind::DiskImage);
    }

    #[test]
    fn names_without_a_real_extension_are_other() {
        for name in ["Makefile", ".png", "trailing.", "x.averyveryverylongone", "ü.é"] {
            assert_eq!(Kind::from_name(name), Kind::Other, "{name}");
        }
    }
}
