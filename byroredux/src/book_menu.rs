//! Read a Skyrim BOOK from the inventory and present its authored text and local illustrations.

use std::io::Cursor;
use std::sync::Arc;

use byroredux_core::ecs::{Resource, World};
use byroredux_native_ui::{BookBlock, BookView, egui};
use byroredux_plugin::esm::reader::GameKind;
use byroredux_plugin::esm::records::{EsmIndex, ItemKind};
use byroredux_renderer::image;
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::App;
use crate::asset_provider::LayeredSources;
use crate::components::LoadedCellIndex;

#[derive(Default)]
pub(crate) struct BookMenu {
    pending: Option<u32>,
    open: Option<OpenBook>,
}

impl Resource for BookMenu {}

struct OpenBook {
    form: u32,
    view: Arc<BookView>,
    return_to_inventory: bool,
}

fn book_text(index: &EsmIndex, form: u32) -> Option<&str> {
    if index.game != GameKind::Skyrim {
        return None;
    }
    match &index.items.get(&form)?.kind {
        ItemKind::Book { text, .. }
            if !text.trim().is_empty()
                && !byroredux_plugin::esm::records::common::is_unresolved_lstring(text) =>
        {
            Some(text)
        }
        _ => None,
    }
}

pub(crate) fn readable(index: Option<&EsmIndex>, form: u32) -> bool {
    index.and_then(|index| book_text(index, form)).is_some()
}

/// A FO3 / FNV skill book: the `(skill AVIF, base points)` its `BOOK` record carries (`DATA` byte 1 is the
/// skill index mapped to `0x4B0..`, with a one-point base), or `None` for a plain book or another game.
pub(crate) fn skill_book(index: Option<&EsmIndex>, form: u32) -> Option<(u32, f32)> {
    let index = index?;
    if index.game != GameKind::Fallout3NV {
        return None;
    }
    match &index.items.get(&form)?.kind {
        ItemKind::Book { teaches_skill, skill_bonus, .. } if *teaches_skill != 0 => {
            Some((*teaches_skill, f32::from((*skill_bonus).max(1))))
        }
        _ => None,
    }
}

/// Called after inventory row validation. Reading does not mutate the stack.
pub(crate) fn request(world: &World, form: u32) -> bool {
    let can_read = world
        .try_resource::<LoadedCellIndex>()
        .is_some_and(|index| book_text(&index.0, form).is_some());
    can_read
        && world
            .try_resource_mut::<BookMenu>()
            .is_some_and(|mut menu| {
                menu.pending = Some(form);
                true
            })
}

pub(crate) fn snapshot(world: &World) -> Option<Arc<BookView>> {
    Some(
        world
            .try_resource::<BookMenu>()?
            .open
            .as_ref()?
            .view
            .clone(),
    )
}

pub(crate) fn status_lines(world: &World) -> Vec<String> {
    let menu = world.try_resource::<BookMenu>();
    let Some(book) = menu.as_ref().and_then(|menu| menu.open.as_ref()) else {
        return vec!["book: closed".into()];
    };
    let mut lines = vec![format!(
        "book {:#010X} {:?}: {} pages",
        book.form,
        book.view.title,
        book.view.pages.len()
    )];
    for (i, page) in book.view.pages.iter().enumerate() {
        for block in page {
            match block {
                BookBlock::Text(text) => {
                    let first_line: String = text
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .chars()
                        .take(80)
                        .collect();
                    lines.push(format!("page {} text: {first_line}", i + 1));
                }
                BookBlock::Illustration { path, texture, .. } => {
                    let [width, height] = texture.size();
                    lines.push(format!(
                        "page {} illustration: {path} ({width}x{height})",
                        i + 1
                    ));
                }
            }
        }
    }
    lines
}

impl App {
    pub(crate) fn present_book_menu(&mut self) {
        let Some(ui) = self.debug_ui.as_ref() else {
            return;
        };
        let visible = ui.book_menu_visible();
        let requested = self
            .world
            .try_resource_mut::<BookMenu>()
            .and_then(|mut menu| {
                if !visible {
                    menu.open = None;
                }
                menu.pending.take()
            });
        let Some(form) = requested else { return };
        if (ui.game_menu_visible() && !ui.inventory_menu_visible() && !visible)
            || self.ui.dialogue_movie.is_some()
            || self.ui.message_box_movie.is_some()
        {
            return;
        }
        let return_to_inventory = ui.inventory_menu_visible()
            || (visible
                && self.world.try_resource::<BookMenu>().is_some_and(|menu| {
                    menu.open
                        .as_ref()
                        .is_some_and(|book| book.return_to_inventory)
                }));
        let index = self
            .world
            .try_resource::<LoadedCellIndex>()
            .map(|index| Arc::clone(&index.0));
        let Some(view) = index.and_then(|index| build_view(&index, form, &ui.egui_ctx)) else {
            return;
        };
        if let Some(mut menu) = self.world.try_resource_mut::<BookMenu>() {
            menu.open = Some(OpenBook {
                form,
                view: Arc::new(view),
                return_to_inventory,
            });
        }
        if let Some(ui) = self.debug_ui.as_mut() {
            ui.open_book_menu();
            self.release_world_input_for_ui();
        }
    }

    pub(crate) fn close_book_menu(&mut self) -> bool {
        let Some(ui) = self.debug_ui.as_mut().filter(|ui| ui.book_menu_visible()) else {
            return false;
        };
        let return_to_inventory = self
            .world
            .try_resource_mut::<BookMenu>()
            .and_then(|mut menu| menu.open.take())
            .is_some_and(|book| book.return_to_inventory);
        if return_to_inventory {
            ui.open_inventory_menu();
        } else {
            ui.close_game_menu();
            self.capture_world_input();
        }
        true
    }
}

enum Markup {
    Text(String),
    Image {
        path: String,
        width: Option<u32>,
        height: Option<u32>,
    },
}

fn image_path(src: &str) -> Option<String> {
    let normalized = src.trim().replace('\\', "/").to_ascii_lowercase();
    let path = normalized.strip_prefix("img://").unwrap_or(&normalized);
    if !path.starts_with("textures/")
        || !path.ends_with(".png")
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        || path.chars().any(|c| c == ':' || c.is_control())
    {
        return None;
    }
    Some(path.to_owned())
}

fn image_tag(tag: &BytesStart<'_>) -> Option<Markup> {
    let mut path = None;
    let mut width = None;
    let mut height = None;
    for attribute in tag.html_attributes().flatten() {
        let Ok(raw) = std::str::from_utf8(&attribute.value) else {
            continue;
        };
        let Ok(value) = quick_xml::escape::unescape(raw) else {
            continue;
        };
        let name = attribute.key.as_ref();
        if name.eq_ignore_ascii_case(b"src") {
            path = image_path(&value);
        } else if name.eq_ignore_ascii_case(b"width") {
            width = value
                .parse::<u32>()
                .ok()
                .filter(|value| (1..=4096).contains(value));
        } else if name.eq_ignore_ascii_case(b"height") {
            height = value
                .parse::<u32>()
                .ok()
                .filter(|value| (1..=4096).contains(value));
        }
    }
    Some(Markup::Image {
        path: path?,
        width,
        height,
    })
}

fn page_blocks(page: &str) -> Vec<Markup> {
    let mut blocks = Vec::new();
    let mut text = String::new();
    let mut reader = Reader::from_str(page);
    let config = reader.config_mut();
    config.allow_dangling_amp = true;
    config.allow_unmatched_ends = true;
    config.check_end_names = false;
    let flush = |text: &mut String, blocks: &mut Vec<Markup>| {
        let content = text.trim();
        if !content.is_empty() {
            blocks.push(Markup::Text(content.to_owned()));
        }
        text.clear();
    };
    loop {
        match reader.read_event() {
            Ok(Event::Text(value)) => {
                if let Ok(value) = value.xml10_content() {
                    text.push_str(&value);
                }
            }
            Ok(Event::GeneralRef(reference)) => {
                if let Ok(Some(c)) = reference.resolve_char_ref() {
                    text.push(c);
                } else if let Ok(name) = reference.decode() {
                    match name.as_ref() {
                        "nbsp" => text.push('\u{a0}'),
                        name => match quick_xml::escape::resolve_xml_entity(name) {
                            Some(value) => text.push_str(value),
                            None => {
                                text.push('&');
                                text.push_str(name);
                                text.push(';');
                            }
                        },
                    }
                }
            }
            Ok(Event::Start(tag) | Event::Empty(tag)) => {
                if tag.name().as_ref().eq_ignore_ascii_case(b"img") {
                    if let Some(image) = image_tag(&tag) {
                        flush(&mut text, &mut blocks);
                        blocks.push(image);
                    }
                } else if tag.name().as_ref().eq_ignore_ascii_case(b"br") {
                    text.push('\n');
                }
            }
            Ok(Event::End(tag))
                if [b"p".as_slice(), b"div"]
                    .iter()
                    .any(|name| tag.name().as_ref().eq_ignore_ascii_case(name)) =>
            {
                text.push('\n')
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    flush(&mut text, &mut blocks);
    blocks
}

fn png(bytes: &[u8], remaining_pixels: &mut u32) -> Option<image::RgbaImage> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(u64::from(*remaining_pixels) * 4);
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png);
    reader.limits(limits);
    let picture = reader.decode().ok()?.into_rgba8();
    *remaining_pixels = remaining_pixels.checked_sub(picture.width() * picture.height())?;
    Some(picture)
}

fn build_view(index: &EsmIndex, form: u32, ctx: &egui::Context) -> Option<BookView> {
    let mut remaining_pixels = 16 * 1024 * 1024;
    let text = book_text(index, form)?;
    let mut sources = None;
    let mut pages = Vec::new();
    let folded = text.to_ascii_lowercase();
    let mut start = 0;
    for end in folded
        .match_indices("[pagebreak]")
        .map(|(start, _)| start)
        .chain(std::iter::once(text.len()))
    {
        let mut page = Vec::new();
        for block in page_blocks(&text[start..end]) {
            match block {
                Markup::Text(text) => page.push(BookBlock::Text(text)),
                Markup::Image {
                    path,
                    width,
                    height,
                } => {
                    let sources = sources.get_or_insert_with(|| {
                        LayeredSources::over(
                            Vec::new(),
                            &crate::cli_args::effective_args(),
                            &["textures\\"],
                            &["--bsa", "--textures-bsa"],
                        )
                    });
                    let Some(picture) = sources
                        .extract(&path.replace('/', "\\"))
                        .and_then(|bytes| png(&bytes, &mut remaining_pixels))
                    else {
                        continue;
                    };
                    let (w, h) = picture.dimensions();
                    let size = match (width, height) {
                        (Some(width), None) => {
                            egui::vec2(width as f32, width as f32 * h as f32 / w as f32)
                        }
                        (None, Some(height)) => {
                            egui::vec2(height as f32 * w as f32 / h as f32, height as f32)
                        }
                        _ => egui::vec2(width.unwrap_or(w) as f32, height.unwrap_or(h) as f32),
                    };
                    let pixels = egui::ColorImage::from_rgba_unmultiplied(
                        [w as usize, h as usize],
                        picture.as_raw(),
                    );
                    let texture = ctx.load_texture(&path, pixels, egui::TextureOptions::LINEAR);
                    page.push(BookBlock::Illustration {
                        path,
                        texture,
                        size,
                    });
                }
            }
        }
        pages.push(page);
        start = end.saturating_add("[pagebreak]".len());
    }
    let item = index.items.get(&form)?;
    Some(BookView {
        title: item.common.full_name.clone(),
        pages,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skyrim_book_markup_keeps_text_and_illustration_in_order() {
        let blocks = page_blocks(
            "<font face='$SkyrimBooks'>Before &amp; after<br>\r\n<img SRC='img://Textures/Interface/Books/Map.PNG' width=290 height='389'>End",
        );
        assert!(matches!(&blocks[..], [
            Markup::Text(first),
            Markup::Image { path, width: Some(290), height: Some(389) },
            Markup::Text(last),
        ] if first == "Before & after" && path == "textures/interface/books/map.png" && last == "End"));
    }

    #[test]
    fn illustrations_are_local_png_asset_keys() {
        for path in [
            "https://example.com/p.png",
            "img://Textures/../../secret.png",
            "C:/Textures/local.png",
            "Textures/book.dds",
        ] {
            assert_eq!(image_path(path), None, "{path}");
        }
        assert_eq!(
            image_path(r"img://Textures\Interface\book.png").as_deref(),
            Some("textures/interface/book.png")
        );
    }
}
