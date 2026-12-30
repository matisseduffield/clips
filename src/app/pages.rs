//! What's behind the other mouse button: the menu, and clearing the history.

use super::{parts::*, settings::Section, *};

const HEADER: f32 = 36.0;
const BAR: f32 = 34.0;

impl App {
    pub(super) fn page_high(&self, page: Page) -> f32 {
        2.0 * MARGIN
            + match page {
                Page::Menu => (5.0 + f32::from(u8::from(notice::offer(&self.updates).is_some()))) * OPTION,
                Page::Copy => self.opened.as_ref().map_or(0.0, opened::Opened::high) - 2.0 * MARGIN,
                Page::News => notice::PAGE - 2.0 * MARGIN,
                _ => HEADER + 24.0 + OPTION + MARGIN + BAR,
            }
    }

    pub(super) fn draw_page(&mut self, ui: &mut egui::Ui, sheet: Rect, page: Page) {
        let mut down = Down { corner: sheet.min + Vec2::splat(MARGIN), y: 0.0 };
        match page {
            Page::Menu => self.menu(ui, &mut down),
            _ => self.clear(ui, &mut down),
        }
    }

    fn menu(&mut self, ui: &egui::Ui, down: &mut Down) {
        if let Some(offer) = notice::offer(&self.updates)
            && option(ui, down.row(OPTION), "update", &offer, Tile::Get, End::Nothing)
        {
            self.updates.get();
            popup::platform::left_menu();
            return self.turn_to(ui.ctx(), Page::News);
        }
        let paused = self.prefs.paused;
        let (words, tile) = if paused { ("Resume", Tile::Play) } else { ("Pause", Tile::Pause) };
        if option(ui, down.row(OPTION), "pause", words, tile, End::Nothing) {
            self.pause(!paused);
        }
        if option(ui, down.row(OPTION), "clear", "Clear history", Tile::Bin, End::Page("")) {
            self.pinned_too = false;
            self.turn_to(ui.ctx(), Page::Clear);
        }
        if option(ui, down.row(OPTION), "settings", "Settings", Tile::Sliders, End::Page("")) {
            return self.open_settings(ui.ctx(), Section::General);
        }
        let words = if self.refused { "Windows refused that" } else { "Start with Windows" };
        if option(ui, down.row(OPTION), "along", words, Tile::Windows, End::Switch(self.along)) {
            self.flip_along();
        }
        if option(ui, down.row(OPTION), "quit", &format!("Quit {NAME}"), Tile::Power, End::Nothing) {
            self.quit();
        }
    }

    fn clear(&mut self, ui: &egui::Ui, down: &mut Down) {
        if header(ui, down.row(HEADER), "Clear history?") {
            return self.turn_to(ui.ctx(), Page::Menu);
        }
        let words = if self.pinned_too { "Everything goes, for good." } else { "Pinned copies stay." };
        let line = down.row(24.0);
        write_mid(ui.painter(), line.center() - vec2(0.0, 5.0), words, medium(13.0), INSIDE - 20.0, QUIET);
        if option(ui, down.row(OPTION), "pinned", "Pinned ones too", Tile::Bin, End::Switch(self.pinned_too)) {
            self.pinned_too = !self.pinned_too;
        }
        down.y += MARGIN;
        let both = down.row(BAR);
        let wide = (INSIDE - MARGIN) / 2.0;
        if button(ui, both.with_max_x(both.left() + wide), "Keep it", Kind::Quiet) {
            self.turn_to(ui.ctx(), Page::Menu);
        }
        if button(ui, both.with_min_x(both.right() - wide), "Clear", Kind::Danger) {
            let (too, now) = (self.pinned_too, (self.clock)());
            self.attempt(|keeper| keeper.clear(too, now));
            self.sound(Sound::Delete);
            popup::platform::left_menu();
            self.turn_to(ui.ctx(), Page::History);
            self.refresh();
            self.settle_height();
        }
    }
}

/// Gives out room from the top down.
struct Down {
    corner: Pos2,
    y: f32,
}

impl Down {
    fn row(&mut self, high: f32) -> Rect {
        let rect = Rect::from_min_size(self.corner + vec2(0.0, self.y), vec2(INSIDE, high));
        self.y += high;
        rect
    }
}
