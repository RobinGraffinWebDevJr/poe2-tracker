//! Onglet « Armées » : troupes, bâtiments, contres et combinaisons de la ligue Conquerors of
//! Wraeclast, lus dans les fichiers du jeu (voir `conquerors`).

use eframe::egui::{self, Color32, RichText, Vec2};

use crate::conquerors::{self, Army, Building, Faction, Reach, Troop};
use crate::i18n::tr_dyn;
use crate::passive_icons::PassiveIcons;
use crate::translate::thousands;
use crate::ui::{CARD_FILL, GOLD, GOLD_DIM, GREEN, ORANGE};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Section {
    #[default]
    Troops,
    Buildings,
    Counters,
    Combos,
}

impl Section {
    const ALL: [Section; 4] = [Section::Troops, Section::Buildings, Section::Counters, Section::Combos];

    fn label(self) -> &'static str {
        match self {
            Section::Troops => tr!("Troupes"),
            Section::Buildings => tr!("Bâtiments"),
            Section::Counters => tr!("Contres"),
            Section::Combos => tr!("Combinaisons"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Sort {
    #[default]
    Power,
    Life,
    Damage,
    Name,
}

impl Sort {
    const ALL: [Sort; 4] = [Sort::Power, Sort::Life, Sort::Damage, Sort::Name];

    fn label(self) -> &'static str {
        match self {
            Sort::Power => tr!("Puissance"),
            Sort::Life => tr!("Vie"),
            Sort::Damage => tr!("Dégâts"),
            Sort::Name => tr!("Nom"),
        }
    }
}

pub struct ArmiesView {
    faction: Faction,
    section: Section,
    sort: Sort,
    /// Mes troupes, dans la vue Contres.
    ally: Faction,
    /// Troupe ennemie choisie dans la vue Contres (nom anglais).
    enemy: Option<String>,
}

impl Default for ArmiesView {
    fn default() -> Self {
        ArmiesView { faction: Faction::Ezomyte, section: Section::default(), sort: Sort::default(), ally: Faction::Ezomyte, enemy: None }
    }
}

const DIM: Color32 = Color32::GRAY;
const RED: Color32 = Color32::from_rgb(220, 110, 100);

fn n(v: i32) -> String {
    thousands(v.max(0) as u64)
}

/// Pastille de texte (étiquette, propriété).
fn chip(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::new().fill(color.gamma_multiply(0.14)).stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.5))).corner_radius(3).inner_margin(egui::Margin::symmetric(5, 1)).show(ui, |ui| {
        ui.label(RichText::new(text).small().color(color));
    });
}

fn stat(ui: &mut egui::Ui, label: &str, value: String) {
    ui.label(RichText::new(label).small().color(DIM));
    ui.label(RichText::new(value).strong().color(Color32::WHITE));
    ui.add_space(6.0);
}

impl ArmiesView {
    pub fn show(&mut self, ui: &mut egui::Ui, rect: egui::Rect, army: &Army, icons: &mut PassiveIcons) {
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect), |ui| {
            ui.horizontal_wrapped(|ui| {
                for f in Faction::ALL {
                    if ui.selectable_label(self.faction == f, RichText::new(tr_dyn(f.label())).size(15.0)).clicked() {
                        self.faction = f;
                        if Faction::PLAYER.contains(&f) {
                            self.ally = f;
                        }
                    }
                }
                ui.add_space(12.0);
                ui.label(RichText::new(tr!("{p} troupes · {b} bâtiments", p = army.of(self.faction).count(), b = army.buildings_of(self.faction).count())).small().color(DIM));
            });
            ui.horizontal(|ui| {
                for s in Section::ALL {
                    if ui.selectable_label(self.section == s, RichText::new(s.label()).strong()).clicked() {
                        self.section = s;
                    }
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.section {
                Section::Troops => self.troops(ui, army, icons),
                Section::Buildings => self.buildings(ui, army, icons),
                Section::Counters => self.counters(ui, army, icons),
                Section::Combos => self.combos(ui, army),
            });
        });
    }

    fn troops(&mut self, ui: &mut egui::Ui, army: &Army, icons: &mut PassiveIcons) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("Trier par")).small().color(DIM));
            for s in Sort::ALL {
                if ui.selectable_label(self.sort == s, s.label()).clicked() {
                    self.sort = s;
                }
            }
        });
        ui.add_space(4.0);
        let mut list: Vec<&Troop> = army.of(self.faction).map(|(_, t)| t).collect();
        match self.sort {
            Sort::Power => list.sort_by(|a, b| b.power.cmp(&a.power).then(b.life.cmp(&a.life))),
            Sort::Life => list.sort_by_key(|t| std::cmp::Reverse(t.life)),
            Sort::Damage => list.sort_by_key(|t| std::cmp::Reverse(t.damage)),
            Sort::Name => list.sort_by(|a, b| a.title().cmp(b.title())),
        }
        let enemy = !Faction::PLAYER.contains(&self.faction);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(8.0);
            for t in list {
                troop_card(ui, army, t, !enemy, icons);
            }
        });
    }

    fn buildings(&mut self, ui: &mut egui::Ui, army: &Army, icons: &mut PassiveIcons) {
        let list: Vec<(usize, &Building)> = army.buildings_of(self.faction).collect();
        if list.is_empty() {
            ui.label(RichText::new(tr!("Ce camp n'a pas de bâtiments : ce sont des ennemis.")).color(DIM));
            return;
        }
        ui.label(RichText::new(tr!("Tout construire : {n} supplies", n = thousands(army.supplies_total(self.faction) as u64))).color(GOLD));
        ui.add_space(6.0);
        let title = |name: &str| army.find(name).map_or_else(|| name.to_string(), |i| army.troops[i].title().to_string());
        for (_, b) in list {
            egui::Frame::new().fill(CARD_FILL).stroke(egui::Stroke::new(1.0, GOLD_DIM.gamma_multiply(0.5))).corner_radius(4).inner_margin(8).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    picture(ui, icons, &b.art, 44.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(b.title()).strong().color(GOLD));
                            ui.label(RichText::new(tr!("{n} supplies", n = n(b.cost))).small().color(DIM));
                        });
                        ui.label(RichText::new(b.text()).small().color(DIM));
                        for r in &b.recruits {
                            ui.label(RichText::new(tr!("Recrute : {t}", t = title(r))).color(GREEN));
                        }
                        for (from, to) in &b.trains {
                            ui.label(RichText::new(tr!("Entraîne : {a} → {b}", a = title(from), b = title(to))).color(GREEN));
                        }
                        if !b.boosts.is_empty() {
                            let names: Vec<String> = b.boosts.iter().map(|t| title(t)).collect();
                            ui.label(RichText::new(tr!("Améliore : {t}", t = names.join(", "))).color(GOLD));
                        }
                    });
                });
            });
            ui.add_space(4.0);
        }
    }

    fn counters(&mut self, ui: &mut egui::Ui, army: &Army, icons: &mut PassiveIcons) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("Mes troupes")).small().color(DIM));
            for f in Faction::PLAYER {
                if ui.selectable_label(self.ally == f, tr_dyn(f.label())).clicked() {
                    self.ally = f;
                }
            }
        });
        let current = self.enemy.as_ref().and_then(|e| army.find(e)).or_else(|| army.of(Faction::Sanguar).next().map(|(i, _)| i));
        let Some(enemy) = current else {
            ui.label(RichText::new(tr!("Aucune troupe ennemie connue.")).color(DIM));
            return;
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("Face à")).small().color(DIM));
            egui::ComboBox::from_id_salt("armies-enemy").width(260.0).selected_text(army.troops[enemy].title()).show_ui(ui, |ui| {
                for f in [Faction::Sanguar, Faction::Neutral, Faction::Ezomyte, Faction::Maraketh, Faction::Karui] {
                    ui.label(RichText::new(tr_dyn(f.label())).small().color(GOLD_DIM));
                    for (i, t) in army.of(f) {
                        if ui.selectable_label(i == enemy, t.title()).clicked() {
                            self.enemy = Some(t.name.clone());
                        }
                    }
                }
            });
        });
        ui.add_space(6.0);
        let foe = &army.troops[enemy];
        troop_card(ui, army, foe, false, icons);
        ui.add_space(8.0);
        ui.label(RichText::new(tr!("Les meilleures troupes contre elle")).color(GOLD).strong());
        ui.label(RichText::new(tr!("Classées par dégâts infligés rapportés aux dégâts reçus. Seules les règles chiffrées du jeu comptent dans les multiplicateurs.")).small().color(DIM));
        ui.add_space(4.0);
        for duel in army.counters(self.ally, enemy) {
            let t = &army.troops[duel.ally];
            egui::Frame::new().fill(CARD_FILL).stroke(egui::Stroke::new(1.0, GOLD_DIM.gamma_multiply(0.4))).corner_radius(4).inner_margin(6).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    picture(ui, icons, &t.art, 36.0);
                    ui.label(RichText::new(t.title()).strong().color(Color32::WHITE));
                    ui.label(RichText::new(tr!("inflige ×{d} · subit ×{t}", d = mult(duel.dealt.mult), t = mult(duel.taken.mult))).color(if duel.score() > 1.0 { GREEN } else if duel.score() < 1.0 { RED } else { DIM }));
                    ui.label(RichText::new(tr!("puissance {p} · vie {l}", p = t.power, l = n(t.life))).small().color(DIM));
                });
                for note in &duel.dealt.notes {
                    ui.label(RichText::new(&note.text).small().color(if note.good { GREEN } else { ORANGE }));
                }
                // Ce que l'ennemi lui fait : un avantage pour lui est un risque pour nous.
                for note in &duel.taken.notes {
                    ui.label(RichText::new(tr!("Elle : {t}", t = note.text)).small().color(if note.good { ORANGE } else { GREEN }));
                }
            });
            ui.add_space(3.0);
        }
    }

    fn combos(&mut self, ui: &mut egui::Ui, army: &Army) {
        let list = army.synergies(self.faction);
        if list.is_empty() {
            ui.label(RichText::new(tr!("Pas de troupe de soutien dans ce camp.")).color(DIM));
            return;
        }
        ui.label(RichText::new(tr!("Les troupes de soutien et ceux qui en profitent. Adjacent : devant, derrière, à gauche et à droite ; aligné : sur la même ligne.")).small().color(DIM));
        ui.add_space(6.0);
        for s in list {
            let t = &army.troops[s.source];
            let who = army.beneficiaries(&s);
            egui::Frame::new().fill(CARD_FILL).stroke(egui::Stroke::new(1.0, GOLD_DIM.gamma_multiply(0.5))).corner_radius(4).inner_margin(8).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t.title()).strong().color(GOLD));
                    let kind = if s.heals { tr!("soigne") } else { tr!("renforce") };
                    ui.label(RichText::new(tr!("{k} : {r}", k = kind, r = tr_dyn(s.reach.label()))).color(GREEN));
                    if s.reach == Reach::Army {
                        ui.label(RichText::new(tr!("(sans portée précise dans le jeu)")).small().color(DIM));
                    }
                });
                ui.label(RichText::new(t.text()).small().color(DIM));
                if s.melee_only {
                    ui.label(RichText::new(tr!("Uniquement la mêlée")).small().color(ORANGE));
                }
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    for i in who {
                        chip(ui, army.troops[i].title(), GOLD_DIM);
                    }
                });
            });
            ui.add_space(4.0);
        }
    }
}

/// Image d'une troupe ou d'un bâtiment, extraite des archives du jeu (comme les icônes de
/// talents) : tient dans un carré de `size`, en gardant ses proportions. La place est gardée
/// tant qu'elle n'est pas prête, pour que la mise en page ne saute pas.
fn picture(ui: &mut egui::Ui, icons: &mut PassiveIcons, art: &str, size: f32) {
    if art.is_empty() {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    if let Some(tex) = icons.get(art) {
        let ratio = tex.size_vec2().x / tex.size_vec2().y.max(1.0);
        let fit = if ratio >= 1.0 { Vec2::new(size, size / ratio) } else { Vec2::new(size * ratio, size) };
        let target = egui::Rect::from_center_size(rect.center(), fit);
        ui.painter().image(tex.id(), target, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
    } else {
        ui.painter().rect_stroke(rect, 3.0, egui::Stroke::new(1.0, GOLD_DIM.gamma_multiply(0.4)), egui::StrokeKind::Inside);
    }
}

/// « 2 », « 0,5 » : un multiplicateur sans zéro inutile.
fn mult(v: f32) -> String {
    crate::i18n::decimal(format!("{}", (v * 100.0).round() / 100.0))
}

fn troop_card(ui: &mut egui::Ui, army: &Army, t: &Troop, with_cost: bool, icons: &mut PassiveIcons) {
    egui::Frame::new().fill(CARD_FILL).stroke(egui::Stroke::new(1.0, GOLD_DIM.gamma_multiply(0.5))).corner_radius(4).inner_margin(8).show(ui, |ui| {
        ui.set_width(330.0);
        ui.horizontal_top(|ui| {
            picture(ui, icons, &t.art, 72.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(t.title()).strong().size(15.0).color(GOLD));
                ui.horizontal_wrapped(|ui| {
                    stat(ui, &tr!("Puissance"), n(t.power));
                    stat(ui, &tr!("Vie"), n(t.life));
                    stat(ui, &tr!("Dégâts"), n(t.damage));
                    if let Some(g) = t.gold {
                        stat(ui, &tr!("Or"), n(g));
                    }
                });
            });
        });
        ui.horizontal_wrapped(|ui| {
            for tag in &t.tags {
                chip(ui, tr_dyn(conquerors::tag_label(tag)), Color32::from_rgb(140, 170, 210));
            }
            for r in &t.resist {
                let weak = r.ends_with("Vulnerable");
                chip(ui, &conquerors::resist_label(r), if weak { RED } else { GREEN });
            }
        });
        if !t.props.is_empty() {
            ui.add_space(2.0);
            for p in &t.props {
                ui.label(RichText::new(format!("• {}", tr_dyn(conquerors::prop_label(p)))).small().color(Color32::from_rgb(210, 200, 180)));
            }
        }
        ui.add_space(2.0);
        ui.label(RichText::new(t.text()).small().italics().color(DIM));
        if with_cost {
            let needed = army.required_buildings(&t.name);
            if !needed.is_empty() {
                let supplies: i32 = needed.iter().map(|&i| army.buildings[i].cost).sum();
                let names: Vec<&str> = needed.iter().map(|&i| army.buildings[i].title()).collect();
                ui.label(RichText::new(tr!("Pour l'avoir : {n} supplies", n = n(supplies))).small().color(GOLD)).on_hover_text(names.join(", "));
            }
        }
    });
}
