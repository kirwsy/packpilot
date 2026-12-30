use crate::nbt::{self, Tag};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub struct World {
    pub path: PathBuf,
    pub folder: String,
    pub name: String,
    pub mode: String,
    pub hardcore: bool,
    pub version: String,
    pub seed: Option<i64>,
    pub size: u64,
    pub last: u64,
    pub backups: usize,
    pub icon: Option<PathBuf>,
    pixels: Option<egui::ColorImage>,
    texture: Option<egui::TextureHandle>,
}
fn thumbnail(file: &Path) -> Option<egui::ColorImage> {
    if super::plain(file).ok()?.len() > 1024 * 1024 {
        return None;
    }
    let bytes = fs::read(file).ok()?;
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(512);
    limits.max_image_height = Some(512);
    limits.max_alloc = Some(8 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().ok()?.thumbnail(64, 64).to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        &img,
    ))
}
impl World {
    pub(super) fn load(path: PathBuf, last: u64, size: u64, backups: usize) -> Self {
        let folder = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let level = path.join("level.dat");
        let icon = path.join("icon.png");
        let pixels = thumbnail(&icon);
        let mut w = Self {
            folder: folder.clone(),
            name: folder,
            path,
            size,
            last,
            backups,
            icon: icon.is_file().then_some(icon),
            pixels,
            texture: None,
            seed: None,
            mode: "Modo desconhecido".into(),
            version: "Versão desconhecida".into(),
            hardcore: false,
        };
        if let Some(bytes) = super::plain(&level)
            .ok()
            .filter(|m| m.len() <= 32 * 1024 * 1024)
            .and_then(|_| fs::read(level).ok())
        {
            if let Ok((_, root)) = nbt::read(&bytes) {
                if let Some(data) = root.get("Data") {
                    w.metadata(data);
                }
            }
        }
        w
    }
    fn metadata(&mut self, data: &Tag) {
        if let Some(name) = data
            .get("LevelName")
            .and_then(Tag::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            self.name = name;
        }
        if let Some(version) = data
            .get("Version")
            .and_then(|t| t.get("Name"))
            .and_then(Tag::as_str)
        {
            self.version = version;
        }
        self.hardcore = matches!(data.get("hardcore"), Some(Tag::Byte(1)));
        self.mode = match data.get("GameType") {
            Some(Tag::Int(0)) => "Sobrevivência",
            Some(Tag::Int(1)) => "Criativo",
            Some(Tag::Int(2)) => "Aventura",
            Some(Tag::Int(3)) => "Espectador",
            _ => "Modo desconhecido",
        }
        .into();
        let long = |v: &Tag| if let Tag::Long(n) = v { Some(*n) } else { None };
        self.seed = data
            .get("WorldGenSettings")
            .and_then(|g| g.get("seed"))
            .and_then(long)
            .or_else(|| data.get("RandomSeed").and_then(long));
        if let Some(ms) = data.get("LastPlayed").and_then(long).filter(|n| *n > 0) {
            self.last = ms as u64 / 1000;
        }
    }
    pub fn texture(&mut self, ctx: &egui::Context) -> Option<egui::TextureId> {
        if let Some(img) = self.pixels.take() {
            self.texture = Some(ctx.load_texture("world-icon", img, egui::TextureOptions::LINEAR));
        }
        self.texture.as_ref().map(|t| t.id())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn modern_and_legacy() {
        let dir = tempfile::tempdir().unwrap();
        let pair = |k: &str, v| (k.as_bytes().to_vec(), v);
        for modern in [true, false] {
            let mut tags = vec![
                pair("LevelName", Tag::Str(b"Casa".to_vec())),
                pair("GameType", Tag::Int(if modern { 1 } else { 0 })),
                pair("hardcore", Tag::Byte(1)),
                pair(
                    "Version",
                    Tag::Compound(vec![pair("Name", Tag::Str(b"1.21".to_vec()))]),
                ),
                pair("RandomSeed", Tag::Long(42)),
                pair("LastPlayed", Tag::Long(123000)),
            ];
            if modern {
                tags.push(pair(
                    "WorldGenSettings",
                    Tag::Compound(vec![pair("seed", Tag::Long(-99))]),
                ));
            }
            let root = Tag::Compound(vec![pair("Data", Tag::Compound(tags))]);
            fs::write(dir.path().join("level.dat"), nbt::write_gz(b"", &root)).unwrap();
            let w = World::load(dir.path().into(), 0, 0, 0);
            assert_eq!(w.name, "Casa");
            assert_eq!(w.version, "1.21");
            assert!(w.hardcore);
            assert_eq!(w.last, 123);
            assert_eq!(w.mode, if modern { "Criativo" } else { "Sobrevivência" });
            assert_eq!(w.seed, Some(if modern { -99 } else { 42 }));
        }
    }
}
