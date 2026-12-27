//! Disco: en qué se va, dibujado como un corte de tierra.

use egui::Ui;

use crate::app::RaizApp;
use crate::kit;

impl RaizApp {
    pub fn ui_disk(&mut self, ui: &mut Ui) {
        let lang = self.lang;
        kit::page(ui, 1200.0, |ui| kit::page_head(ui, lang.pick("¿En qué se va tu disco?", "What fills your disk?"), "", |_| {}));
    }
}
