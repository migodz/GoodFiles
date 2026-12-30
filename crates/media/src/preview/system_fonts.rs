//! Fonts of Windows for documents that do not contain theirs.

use hayro::hayro_interpret::font::{FallbackFontQuery, FontData, FontQuery, StandardFont};
use hayro::hayro_interpret::hayro_cmap::CidFamily;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Fonts for Chinese have about 20 MB.
const LARGEST: u64 = 64 << 20;

/// Files that were read stay in memory until the process ends, which is soon after it has
/// nothing to do.
pub struct Fonts {
    /// `None` on other systems, where only the fonts within the program are used.
    folder: Option<PathBuf>,
    files: Mutex<HashMap<&'static str, Option<FontData>>>,
}

impl Default for Fonts {
    fn default() -> Self {
        Self::new(std::env::var_os("WINDIR").map(|windows| PathBuf::from(windows).join("Fonts")))
    }
}

impl Fonts {
    pub fn new(folder: Option<PathBuf>) -> Self {
        Self {
            folder,
            files: Mutex::default(),
        }
    }

    /// The font that comes closest, and its number within the file.
    pub fn find(&self, query: &FontQuery) -> Option<(FontData, u32)> {
        let (files, standard): (&[&str], _) = match query {
            FontQuery::Standard(standard) => (standard_files(*standard), *standard),
            FontQuery::Fallback(query) => {
                let standard = query.pick_standard_font();
                (fallback_files(query, standard), standard)
            }
        };
        let found = files.iter().find_map(|file| self.load(file));
        // The first font of a collection is the usual one, such as SimSun and not NSimSun.
        Some(found.map_or_else(|| standard.get_font_data(), |found| (found, 0)))
    }

    fn load(&self, name: &'static str) -> Option<FontData> {
        let folder = self.folder.as_ref()?;
        let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());
        let read = || {
            let path = folder.join(name);
            let length = std::fs::metadata(&path).ok()?.len();
            let bytes = (length <= LARGEST).then(|| std::fs::read(path).ok())??;
            Some(Arc::new(bytes) as FontData)
        };
        files.entry(name).or_insert_with(read).clone()
    }
}

/// Every PDF program knows these. Arial and the others have the same widths as the originals.
fn standard_files(font: StandardFont) -> &'static [&'static str] {
    match font {
        StandardFont::Helvetica => &["arial.ttf"],
        StandardFont::HelveticaBold => &["arialbd.ttf"],
        StandardFont::HelveticaOblique => &["ariali.ttf"],
        StandardFont::HelveticaBoldOblique => &["arialbi.ttf"],
        StandardFont::Courier => &["cour.ttf"],
        StandardFont::CourierBold => &["courbd.ttf"],
        StandardFont::CourierOblique => &["couri.ttf"],
        StandardFont::CourierBoldOblique => &["courbi.ttf"],
        StandardFont::TimesRoman => &["times.ttf"],
        StandardFont::TimesBold => &["timesbd.ttf"],
        StandardFont::TimesItalic => &["timesi.ttf"],
        StandardFont::TimesBoldItalic => &["timesbi.ttf"],
        // The program contains these with the characters in the expected places.
        StandardFont::Symbol | StandardFont::ZapfDingBats => &[],
    }
}

fn fallback_files(query: &FallbackFontQuery, standard: StandardFont) -> &'static [&'static str] {
    /// Part of a name without spaces and hyphens, and the files for the ordinary and the bold
    /// style.
    const NAMED: [(&str, &[&str], &[&str]); 22] = [
        ("yahei", &["msyh.ttc"], &["msyhbd.ttc", "msyh.ttc"]),
        ("微软雅黑", &["msyh.ttc"], &["msyhbd.ttc", "msyh.ttc"]),
        (
            "simhei",
            &["simhei.ttf", "msyh.ttc"],
            &["simhei.ttf", "msyhbd.ttc"],
        ),
        (
            "黑体",
            &["simhei.ttf", "msyh.ttc"],
            &["simhei.ttf", "msyhbd.ttc"],
        ),
        (
            "kaiti",
            &["simkai.ttf", "simsun.ttc"],
            &["simkai.ttf", "simsun.ttc"],
        ),
        (
            "楷体",
            &["simkai.ttf", "simsun.ttc"],
            &["simkai.ttf", "simsun.ttc"],
        ),
        (
            "fangsong",
            &["simfang.ttf", "simsun.ttc"],
            &["simfang.ttf", "simsun.ttc"],
        ),
        (
            "仿宋",
            &["simfang.ttf", "simsun.ttc"],
            &["simfang.ttf", "simsun.ttc"],
        ),
        (
            "dengxian",
            &["Deng.ttf", "msyh.ttc"],
            &["Dengb.ttf", "msyhbd.ttc"],
        ),
        ("simsun", &["simsun.ttc"], &["simsun.ttc"]),
        ("宋体", &["simsun.ttc"], &["simsun.ttc"]),
        ("jhenghei", &["msjh.ttc"], &["msjhbd.ttc", "msjh.ttc"]),
        (
            "mingliu",
            &["mingliu.ttc", "msjh.ttc"],
            &["msjhbd.ttc", "msjh.ttc"],
        ),
        (
            "meiryo",
            &["meiryo.ttc", "msgothic.ttc"],
            &["meiryob.ttc", "msgothic.ttc"],
        ),
        ("malgun", &["malgun.ttf"], &["malgunbd.ttf", "malgun.ttf"]),
        ("calibri", &["calibri.ttf"], &["calibrib.ttf"]),
        ("cambria", &["cambria.ttc"], &["cambriab.ttf"]),
        ("consolas", &["consola.ttf"], &["consolab.ttf"]),
        ("georgia", &["georgia.ttf"], &["georgiab.ttf"]),
        ("tahoma", &["tahoma.ttf"], &["tahomabd.ttf"]),
        ("verdana", &["verdana.ttf"], &["verdanab.ttf"]),
        ("segoeui", &["segoeui.ttf"], &["segoeuib.ttf"]),
    ];
    let names = [
        &query.post_script_name,
        &query.font_name,
        &query.font_family,
    ];
    for name in names.into_iter().flatten() {
        let name = name.to_lowercase().replace([' ', '-', '_'], "");
        let named = NAMED.iter().find(|(part, ..)| name.contains(part));
        if let Some((_, ordinary, bold)) = named {
            return if query.is_bold { bold } else { ordinary };
        }
    }
    let family = query
        .character_collection
        .as_ref()
        .map(|found| &found.family);
    match (family, query.is_serif, query.is_bold) {
        (Some(CidFamily::AdobeGB1), true, _) => &["simsun.ttc", "msyh.ttc"],
        (Some(CidFamily::AdobeGB1), false, false) => &["msyh.ttc", "simsun.ttc"],
        (Some(CidFamily::AdobeGB1), false, true) => &["msyhbd.ttc", "msyh.ttc", "simhei.ttf"],
        (Some(CidFamily::AdobeCNS1), _, false) => &["msjh.ttc", "mingliu.ttc", "msyh.ttc"],
        (Some(CidFamily::AdobeCNS1), _, true) => &["msjhbd.ttc", "msjh.ttc", "msyhbd.ttc"],
        (Some(CidFamily::AdobeJapan1), _, _) => &["msgothic.ttc", "YuGothM.ttc", "msyh.ttc"],
        (Some(CidFamily::AdobeKorea1), _, false) => &["malgun.ttf", "batang.ttc"],
        (Some(CidFamily::AdobeKorea1), _, true) => &["malgunbd.ttf", "malgun.ttf"],
        _ => standard_files(standard),
    }
}
