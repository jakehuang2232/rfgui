//! The pictures of what is behind elements, kept while that stays the same.
//!
//! A picture is made from what its target holds below one entry. When that
//! changed, or the element shows another part of it, the picture is made for
//! this frame only: while something moves back there, the next frame needs
//! another one anyway. The first frame in which it stayed the same makes one
//! to keep.

use rustc_hash::FxHashMap;

use super::changes::{Area, Change, Changes};
use crate::view::frame_graph::PersistentTextureKey;
use crate::view::frame_graph::scene::CommandId;
use crate::view::frame_graph::scene::isolate::SectionKey;
use crate::view::frame_graph::texture_resource::{TextureDesc, TextureHandle};
use crate::view::raster_cost::texture_desc_payload_bytes;
use crate::view::render_pass::backdrop::Picture;

/// Names the texture of a picture. Never used again for another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PictureTexture(pub u64);

impl From<PictureTexture> for PersistentTextureKey {
    fn from(PictureTexture(id): PictureTexture) -> Self {
        Self::BackdropPicture(id)
    }
}

/// What a frame does for a command that shows a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PictureUse {
    /// The graph has it already.
    Made(TextureHandle),
    /// Makes it. Without a texture to keep, into one for this frame.
    Make(Option<PictureTexture>),
    /// Shows what the texture already holds.
    Reuse(PictureTexture),
}

#[derive(Default)]
pub(crate) struct Backdrops {
    /// Of the last frame that drew anything, or of the open one.
    records: FxHashMap<CommandId, Record>,
    last_texture: u64,
    open: Option<Open>,
}

struct Record {
    /// The root target has no key.
    target: Option<SectionKey>,
    index: usize,
    picture: Picture,
    texture: Option<PictureTexture>,
    /// The texture holds the picture.
    is_held: bool,
    /// The open frame draws the picture into the texture.
    is_drawn: bool,
}

/// What there is only while a graph is built.
struct Open {
    last: FxHashMap<CommandId, Record>,
    changes: FxHashMap<Option<SectionKey>, Changes>,
    /// Bytes that may still be kept.
    room: u64,
    made: FxHashMap<CommandId, TextureHandle>,
    released: Vec<PictureTexture>,
    /// Of the next command that shows a picture.
    place: Option<Place>,
}

/// Which entry of a target a command is drawn for.
#[derive(Clone, Copy)]
pub(super) struct Place {
    pub target: Option<SectionKey>,
    pub index: usize,
    pub command: CommandId,
    /// Without others it could be behind.
    pub is_alone: bool,
}

impl Backdrops {
    /// Begins with a frame that draws lists with these `changes`, and may
    /// keep `room` bytes. It has to [`close`](Self::close) once they are
    /// drawn, and to [`end`](Self::end).
    pub(crate) fn open(
        &mut self,
        changes: FxHashMap<Option<SectionKey>, Changes>,
        room: u64,
        is_resident: impl Fn(PictureTexture, &TextureDesc) -> bool,
    ) {
        self.end(false);
        let mut last = std::mem::take(&mut self.records);
        for record in last.values_mut() {
            let desc = record.picture.desc();
            record.is_held &= record.texture.is_some_and(|it| is_resident(it, &desc));
        }
        self.open = Some(Open {
            last,
            changes,
            room,
            made: FxHashMap::default(),
            released: Vec::new(),
            place: None,
        });
    }

    /// Where the next command is drawn. Nothing is kept for one without a
    /// place.
    pub(super) fn set_place(&mut self, place: Option<Place>) {
        if let Some(open) = &mut self.open {
            open.place = place;
        }
    }

    /// Where to take `picture` from for a command that covers `shown`.
    pub(crate) fn find(&mut self, picture: &Picture, shown: Area) -> PictureUse {
        let once = PictureUse::Make(None);
        let Some(open) = &mut self.open else {
            return once;
        };
        let Some(place) = open.place else {
            return once;
        };
        if let Some(&texture) = open.made.get(&place.command) {
            return PictureUse::Made(texture);
        }
        let Some(changes) = open.changes.get_mut(&place.target) else {
            return once;
        };
        let last = open.last.remove(&place.command);
        let has_same = |last: &Record| {
            place.is_alone
                && last.target == place.target
                && (changes.is_resized || last.index == place.index)
                && last.picture == *picture
                && !changes.reach(&picture.area(), place.index)
        };
        let is_same = last.as_ref().is_some_and(has_same);
        if !is_same {
            changes.all.push(Change {
                area: shown,
                below: place.index,
            });
        }
        let old = last.and_then(|last| Some((last.texture?, last.is_held)));
        let bytes = texture_desc_payload_bytes(&picture.desc()).bytes;
        let left = open.room.checked_sub(bytes).filter(|_| is_same);
        open.room = left.unwrap_or(open.room);
        let (texture, is_held) = match (left, old) {
            (Some(_), Some((texture, is_held))) => (Some(texture), is_held),
            (Some(_), None) => {
                self.last_texture += 1;
                (Some(PictureTexture(self.last_texture)), false)
            }
            (None, old) => {
                open.released.extend(old.map(|(texture, _)| texture));
                (None, false)
            }
        };
        let record = Record {
            target: place.target,
            index: place.index,
            picture: picture.clone(),
            texture,
            is_held,
            is_drawn: texture.is_some() && !is_held,
        };
        self.records.insert(place.command, record);
        match texture {
            Some(texture) if is_held => PictureUse::Reuse(texture),
            texture => PictureUse::Make(texture),
        }
    }

    /// The graph has the picture asked for last in `texture`.
    pub(crate) fn note(&mut self, texture: TextureHandle) {
        if let Some(open) = &mut self.open
            && let Some(place) = open.place
        {
            open.made.insert(place.command, texture);
        }
    }

    /// Every list is drawn. Returns the textures nothing needs any more,
    /// those of commands that were not drawn among them.
    pub(crate) fn close(&mut self) -> Vec<PictureTexture> {
        let Some(mut open) = self.open.take() else {
            return Vec::new();
        };
        let unused = open.last.into_values();
        open.released
            .extend(unused.filter_map(|record| record.texture));
        open.released
    }

    /// The frame is over.
    pub(crate) fn end(&mut self, submitted: bool) {
        for record in self.records.values_mut() {
            record.is_held |= std::mem::take(&mut record.is_drawn) && submitted;
        }
    }

    /// Something is missing from what the frame drew.
    pub(crate) fn distrust(&mut self) {
        for record in self.records.values_mut() {
            record.is_drawn = false;
        }
    }

    /// The same commands draw something else from now on.
    pub(crate) fn forget(&mut self) -> Vec<PictureTexture> {
        let records = std::mem::take(&mut self.records);
        records.into_values().filter_map(|it| it.texture).collect()
    }

    /// The textures that hold something a later frame can show.
    pub(crate) fn held(&self) -> impl Iterator<Item = PictureTexture> {
        let held = self.records.values().filter(|record| record.is_held);
        held.filter_map(|record| record.texture)
    }
}
