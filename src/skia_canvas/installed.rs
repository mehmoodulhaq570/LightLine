//! Every installed font, as the worker found them, and which one to open for
//! a character the open ones lack.
//!
//! The fonts text is drawn with are opened one family at a time, when a
//! character needs it. `cosmic-text` given all of them opens each to compare
//! weights, and again to look for a character that none has.

use super::fonts::{faces_of, path_of};
use cosmic_text::fontdb::{Database, FaceInfo};
use cosmic_text::skrifa::{FontRef, MetadataProvider};
use cosmic_text::{Fallback, FontSystem, PlatformFallback};
use std::collections::HashMap;
use unicode_script::{Script, UnicodeScript};

/// No font has the character.
const NONE: u32 = u32::MAX;

pub(super) struct Installed {
    fonts: Database,
    families: Vec<String>,
    /// For each 256 characters some font has, the best family for each: how
    /// far down the lists it is, then its place in `families`.
    best: HashMap<u32, Box<[u32; 256]>>,
}

impl Installed {
    /// Reads which characters each family of `fonts` has. Slow: for the
    /// worker.
    pub(super) fn new(fonts: Database, locale: &str) -> Self {
        // The order `cosmic-text` tries families in: those for the
        // character's script, those for any, then all others.
        let lists = PlatformFallback;
        let mut scripts: HashMap<Script, &[&str]> = HashMap::new();
        let mut families: Vec<String> = Vec::new();
        for face in fonts.faces() {
            if let Some((name, _)) = face.families.first()
                && !lists.forbidden_fallback().contains(&name.as_str())
                && !families.contains(name)
            {
                families.push(name.clone());
            }
        }
        families.truncate(usize::from(u16::MAX));
        let mut best: HashMap<u32, Box<[u32; 256]>> = HashMap::new();
        for (index, family) in families.iter().enumerate() {
            let common = lists.common_fallback();
            let common = common.iter().position(|name| name == family);
            let common = common.map_or(1024, |place| 64 + place);
            let Some(id) = faces_of(&fonts, family).first().map(|face| face.id) else {
                continue;
            };
            fonts.with_face_data(id, |data, face| {
                let Ok(font) = FontRef::from_index(data, face) else {
                    return;
                };
                for (code, _) in font.charmap().mappings() {
                    let Some(ch) = char::from_u32(code) else {
                        continue;
                    };
                    let script = ch.script();
                    let list = scripts
                        .entry(script)
                        .or_insert_with(|| lists.script_fallback(script, locale));
                    let place = list.iter().position(|name| name == family);
                    let place = ((place.unwrap_or(common) << 16) | index) as u32;
                    let page = best
                        .entry(code >> 8)
                        .or_insert_with(|| Box::new([NONE; 256]));
                    let kept = &mut page[(code & 0xff) as usize];
                    *kept = place.min(*kept);
                }
            });
        }
        Self {
            fonts,
            families,
            best,
        }
    }

    pub(super) fn fonts(&self) -> &Database {
        &self.fonts
    }

    /// The family to draw `ch` with where the open fonts lack it. `None` if
    /// no font has it.
    pub(super) fn family_for(&self, ch: char) -> Option<&str> {
        let code = u32::from(ch);
        let place = self.best.get(&(code >> 8))?[(code & 0xff) as usize];
        if place == NONE {
            return None;
        }
        self.families
            .get((place & 0xffff) as usize)
            .map(String::as_str)
    }

    /// Adds `family` to the fonts of `system`, unless it's there. Those
    /// there keep their ids.
    pub(super) fn open(&self, system: &mut FontSystem, family: &str) {
        let named = |face: &FaceInfo| face.families.iter().any(|(name, _)| name == family);
        if system.db().faces().any(named) {
            return;
        }
        let faces = faces_of(&self.fonts, family);
        if faces.iter().all(|face| path_of(face).is_none()) {
            return;
        }
        let open = system.db_mut();
        for face in faces {
            open.push_face_info(face.clone());
        }
    }
}
