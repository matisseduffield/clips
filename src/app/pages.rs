//! What's behind the other mouse button: the menu. And how big each page is.

use super::{settings::Section, *};

impl App {
    fn in_menu(&self) -> [Choice; 3] {
        [if self.prefs.paused { Choice::Resume } else { Choice::Pause }, Choice::Settings, Choice::Quit]
    }

    /// How big the sheet of a page is.
    pub(super) fn page_size(&self, page: Page) -> Vec2 {
        match page {
            Page::Menu => menu::size(&self.in_menu(), &self.updates),
            Page::Copy => vec2(pull::wide(), self.opened.as_ref().map_or(0.0, opened::Opened::high)),
            _ => vec2(WIDTH, notice::PAGE),
        }
    }

    pub(super) fn menu(&mut self, ui: &egui::Ui, sheet: Rect) {
        match menu::draw(ui, sheet, &self.in_menu(), &self.updates) {
            None => {}
            Some(menu::Pressed::Update) => {
                popup::platform::left_menu();
                self.turn_to(ui.ctx(), Page::News);
            }
            Some(menu::Pressed::Of(Choice::Settings)) => self.open_settings(ui.ctx(), Section::General),
            Some(menu::Pressed::Of(Choice::Quit)) => self.quit(),
            Some(menu::Pressed::Of(_)) => self.pause(!self.prefs.paused),
        }
    }
}
