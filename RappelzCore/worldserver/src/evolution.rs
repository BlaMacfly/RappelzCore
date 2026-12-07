//! Évolution des créatures (docs/re/summon_protocol.md §16) : chez un éleveur (`NPC_CreatureSetup_*`),
//! une créature de stade 1 au niveau 50, ou de stade 2 au niveau 100, passe à sa forme suivante
//! (`Creature.evolve_target`). Elle doit être dans sa carte, pas invoquée.
//!
//! Le client n'a pas de paquet de demande : tout passe par le dialogue du PNJ (textes 90100113 à
//! 90100117). Le serveur envoie ensuite TS_SC_SUMMON_EVOLUTION (307), la fiche 301 avec le nouveau
//! code et la carte, dont le `summon_code` change.

use anyhow::Result;
use rz_database::pets;
use rz_proto::msg_game as game;

use crate::gameplay::ITEM_HANDLE_BASE;
use crate::session::Session;
use crate::summons::summon_handle;

/// Menu de l'éleveur (texte 90010064 « Évolution de Créature »).
pub const MENU_TRIGGER: &str = "creature_evolution_list()";
/// Choix d'une créature : `creature_evolution(<handle de carte>)`, comme la commande `/run` du client.
const CHOOSE: &str = "creature_evolution(";
/// Confirmation : `creature_evolution_confirm(<handle de carte>)`.
const CONFIRM: &str = "creature_evolution_confirm(";

/// Textes de l'éleveur de Laksy (Andariel, 1001) ; les autres villes ont les mêmes en 902…/904….
mod text {
    pub const MENU: i32 = 90_010_064;
    pub const WHICH: i32 = 90_100_113;
    pub const NONE: i32 = 90_100_114;
    pub const SUMMONED: i32 = 90_100_115;
    pub const CONFIRM: i32 = 90_100_116;
    pub const DONE: i32 = 90_100_117;
}

/// Le trigger relève-t-il de l'évolution ?
pub fn handles(trigger: &str) -> bool {
    trigger == MENU_TRIGGER || trigger.starts_with(CHOOSE) || trigger.starts_with(CONFIRM)
}

/// Handle de carte entre parenthèses.
fn card_arg(trigger: &str, prefix: &str) -> Option<u32> {
    trigger.strip_prefix(prefix)?.strip_suffix(')')?.trim().parse().ok()
}

impl Session {
    /// Entrée de menu ajoutée au dialogue d'un éleveur.
    pub(crate) fn evolution_menu_entry(&self) -> (String, String) {
        let label = self.ctx.data.strings.get(text::MENU);
        (if label.is_empty() { "Évolution de Créature" } else { label }.to_string(), MENU_TRIGGER.to_string())
    }

    /// TS_CS_DIALOG d'un trigger d'évolution, auprès d'un éleveur toujours visible.
    pub(crate) async fn evolution_dialog(&mut self, trigger: &str) -> Result<()> {
        let Some(npc_handle) = self.dialog_npc else { return Ok(()) };
        let Some((_, title)) = self.npc_at(npc_handle).filter(|(id, _)| self.ctx.data.is_breeder(*id)) else {
            self.dialog_npc = None;
            return Ok(());
        };
        let (text, menu) = if trigger == MENU_TRIGGER {
            self.evolution_list()
        } else if let Some(card) = card_arg(trigger, CONFIRM) {
            self.evolve(card).await?
        } else if let Some(card) = card_arg(trigger, CHOOSE) {
            self.evolution_choice(card)
        } else {
            return Ok(());
        };
        let mut menu = menu;
        menu.push(("Au revoir".to_string(), "close".to_string()));
        self.send(&game::ScDialog { dialog_type: game::dialog_type::NPC, npc_handle, title, text, menu });
        Ok(())
    }

    fn line(&self, id: i32, name: &str) -> String {
        self.ctx.data.strings.get(id).replace("#@creature_name@#", name)
    }

    /// Créatures prêtes : (handle de carte, nom, niveau).
    fn evolvable(&self) -> Vec<(u32, String, u16)> {
        let Some(g) = &self.in_game else { return Vec::new() };
        g.pets
            .iter()
            .filter(|p| g.items.iter().any(|i| i.guid == p.card && i.in_bag()))
            .filter(|p| {
                let def = self.ctx.data.creatures.get(p.entry);
                def.and_then(|d| d.evolve_level()).is_some_and(|l| p.level >= l)
                    && def.is_some_and(|d| self.ctx.data.creatures.get(d.evolve_target).is_some())
            })
            .map(|p| (ITEM_HANDLE_BASE + p.card, p.name.clone(), p.level))
            .collect()
    }

    fn evolution_list(&self) -> (String, Vec<(String, String)>) {
        let ready = self.evolvable();
        if ready.is_empty() {
            return (self.line(text::NONE, ""), Vec::new());
        }
        let menu = ready.into_iter().map(|(h, name, level)| (format!("{name} (Niv. {level})"), format!("{CHOOSE}{h})"))).collect();
        (self.line(text::WHICH, ""), menu)
    }

    fn evolution_choice(&self, card_handle: u32) -> (String, Vec<(String, String)>) {
        let Some((_, name, _)) = self.evolvable().into_iter().find(|(h, ..)| *h == card_handle) else {
            return (self.line(text::NONE, ""), Vec::new());
        };
        if self.is_summoned(card_handle) {
            return (self.line(text::SUMMONED, &name), Vec::new());
        }
        (self.line(text::CONFIRM, &name), vec![("Oui".to_string(), format!("{CONFIRM}{card_handle})"))])
    }

    /// Évolution confirmée : contrôles refaits, puis `character_pet` (forme, nom) avant les paquets.
    async fn evolve(&mut self, card_handle: u32) -> Result<(String, Vec<(String, String)>)> {
        if !self.evolvable().iter().any(|(h, ..)| *h == card_handle) {
            return Ok((self.line(text::NONE, ""), Vec::new()));
        }
        let pet = self.pet_of(card_handle).cloned().expect("créature prête");
        if self.is_summoned(card_handle) {
            return Ok((self.line(text::SUMMONED, &pet.name), Vec::new()));
        }
        let ctx = self.ctx.clone();
        let old = *ctx.data.creatures.get(pet.entry).expect("forme connue");
        let new = *ctx.data.creatures.get(old.evolve_target).expect("forme suivante connue");
        // Un nom jamais changé suit la forme (« Loup Bleu » → nom de la forme suivante) [D].
        let default_name = |name_id| ctx.data.strings.get(name_id).chars().take(18).collect::<String>();
        let name = if pet.name == default_name(old.name_id) && !default_name(new.name_id).is_empty() {
            default_name(new.name_id)
        } else {
            pet.name.clone()
        };
        // Niveau atteint au stade quitté : onglet de l'ancienne forme (socket de la carte).
        let mut progress = self.creature_progress(pet.card);
        if (1..=2).contains(&old.form) {
            progress.set_stage_level(old.form, pet.level);
        }
        pets::evolve(&ctx.chars, pet.card, new.id, &name, &progress).await?;
        let g = self.in_game.as_mut().unwrap();
        g.creature_progress.insert(pet.card, progress);
        let p = g.pets.iter_mut().find(|p| p.card == pet.card).unwrap();
        (p.entry, p.name) = (new.id, name.clone());
        let p = p.clone();
        let handle = summon_handle(p.card);
        self.send(&game::ScSummonEvolution { card_handle, summon_handle: handle, name: name.clone(), code: new.id as i32 });
        self.send(&game::ScAddSummonInfo {
            card_handle,
            summon_handle: handle,
            name: p.name.clone(),
            code: p.entry as i32,
            level: i32::from(p.level),
            sp: 0,
        });
        if let Some(item) = self.in_game.as_ref().unwrap().items.iter().find(|i| i.guid == p.card).cloned() {
            let info = self.item_info(&item);
            self.send(&game::ScInventory { items: vec![info] });
        }
        tracing::info!("évolution : carte {} créature {} → {} « {name} » niveau {}", p.card, old.id, new.id, p.level);
        Ok((self.line(text::DONE, &name), Vec::new()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triggers() {
        assert!(handles(MENU_TRIGGER) && handles("creature_evolution(1610612739)") && handles("creature_evolution_confirm(7)"));
        assert!(!handles("open_storage()") && !handles("market"));
        assert_eq!(card_arg("creature_evolution(1610612739)", CHOOSE), Some(1_610_612_739));
        assert_eq!(card_arg("creature_evolution_confirm(7)", CONFIRM), Some(7));
        // Le préfixe de choix ne doit pas avaler la confirmation.
        assert_eq!(card_arg("creature_evolution_confirm(7)", CHOOSE), None);
        assert_eq!(card_arg("creature_evolution(x)", CHOOSE), None);
    }
}
