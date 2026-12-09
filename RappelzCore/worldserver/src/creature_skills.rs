//! Compétences des créatures (docs/re/summon_protocol.md §18).
//!
//! - JP de la créature : gagnés avec son EXP, envoyés par TS_SC_EXP_UPDATE (1003) sur son handle ;
//! - apprentissage : TS_CS_LEARN_SKILL (402) avec `target` = handle de la créature, règles de
//!   `SkillBook::creature_offer` ; réponse 1003, TS_SC_SKILL_LIST (403) sur la créature, TS_SC_RESULT ;
//! - niveaux de stade : `socket[1..3]` de la carte dans TS_SC_INVENTORY (207), recopiés par le client
//!   dans la fiche (FUN_00710e80) pour ses onglets et le filtre `job_lv` ;
//! - dos de la carte : TS_CS_SUMMON_CARD_SKILL_LIST (452) → TS_SC_SKILL_LEVEL_LIST (451).
//!
//! Lancement par la créature (TS_CS_SKILL avec son handle, §19) : contrôles ici, déroulement dans
//! `spells.rs` (dégâts physiques et magiques, malédictions sur les monstres).
use crate::gameplay::InvItem;
use crate::session::Session;
use crate::spells::{Known, Refusal};
use rz_rappelz::spells::{SpellKind, SpellQuote};
use crate::summons::summon_handle;
use anyhow::Result;
use rz_database::pets::{self, Pet, PetProgress};
use rz_proto::msg_game as game;
use rz_rappelz::creatures::CreatureBook;
use rz_rappelz::skills::{CreatureStage, LearnStatus};

/// Niveaux atteints aux stades 1..3 (0 = stade non atteint). Stade courant : niveau actuel ; stade
/// quitté : niveau enregistré à l'évolution, sinon seuil d'évolution de la forme (50 / 100) [D].
pub fn stage_levels(book: &CreatureBook, pet: &Pet, progress: &PetProgress) -> [u16; 3] {
    let chain = book.chain(pet.entry);
    let last = chain.len().saturating_sub(1);
    let mut levels = [0; 3];
    for (i, form) in chain.iter().enumerate().take(3) {
        levels[i] = if i == last {
            pet.level
        } else {
            progress.stage_level(i as u8 + 1).or(form.evolve_level()).unwrap_or(pet.level).min(pet.level)
        };
    }
    levels
}

/// Arbres de toutes les formes de la chaîne, chacun avec le niveau de son stade.
pub fn stages(book: &CreatureBook, pet: &Pet, progress: &PetProgress) -> Vec<CreatureStage> {
    let levels = stage_levels(book, pet, progress);
    book.chain(pet.entry)
        .iter()
        .zip(levels)
        .flat_map(|(form, level)| form.skill_trees.into_iter().filter(|t| *t != 0).map(move |tree| CreatureStage { tree, level }))
        .collect()
}

fn reason(status: LearnStatus) -> &'static str {
    match status {
        LearnStatus::NotEnoughJp => "La créature n'a pas assez de JP.",
        LearnStatus::JobLevel | LearnStatus::PlayerLevel => "Niveau de la créature insuffisant.",
        LearnStatus::Prerequisite => "Compétence préalable manquante ou carte pas assez améliorée.",
        LearnStatus::Maximum => "Niveau maximal de la compétence atteint.",
        LearnStatus::WrongJob | LearnStatus::UnknownSkill => "Cette créature ne peut pas apprendre cette compétence.",
        LearnStatus::UnsupportedRule | LearnStatus::InvalidData => "Apprentissage non pris en charge pour cette compétence.",
        LearnStatus::Ready => "",
    }
}

impl Session {
    pub(crate) fn creature_progress(&self, card: u32) -> PetProgress {
        self.in_game.as_ref().and_then(|g| g.creature_progress.get(&card).cloned()).unwrap_or_default()
    }

    /// `socket[4]` d'une carte de créature : `[identifiant, stade 1, stade 2, stade 3]`.
    ///
    /// `socket[0]` doit être stable et propre à la carte : un raccourci de compétence de créature le
    /// garde et le client y retrouve la carte à la connexion suivante (FUN_006e5640, seul lecteur ;
    /// `docs/re/settings_protocol.md`). C'est le guid de la carte, aussi `character_pet.id`.
    pub(crate) fn card_sockets(&self, it: &InvItem) -> [i32; 4] {
        let Some(pet) = self.pet_of(it.handle()) else { return [0; 4] };
        let l = stage_levels(&self.ctx.data.creatures, pet, &self.creature_progress(pet.card));
        [pet.card as i32, i32::from(l[0]), i32::from(l[1]), i32::from(l[2])]
    }

    /// Progression lue en base (connexion, carte reçue) ; à appeler avant `send_pet`.
    pub(crate) async fn load_creature_progress(&mut self, card: u32) -> Result<()> {
        let progress = pets::progress(&self.ctx.chars, card).await?;
        if let Some(g) = self.in_game.as_mut() {
            g.creature_progress.insert(card, progress);
        }
        Ok(())
    }

    /// Compétences de la créature que `spells.rs` sait lancer : niveau, recharge et clé.
    pub(crate) fn creature_known_spells(&self, card: u32) -> Vec<Known> {
        self.creature_progress(card)
            .skills
            .into_iter()
            .filter_map(|(id, level)| self.ctx.data.spells.quote(id, level).map(|q| (id, level, q.cooldown, q.group)))
            .collect()
    }

    /// TS_SC_SKILL_LIST sur la créature : liste complète (`modification_type` 1) ou une compétence (0),
    /// avec les recharges en cours.
    pub(crate) fn send_creature_skills(&self, card: u32, only: Option<u32>) {
        let progress = self.creature_progress(card);
        let handle = summon_handle(card);
        let cooldowns: std::collections::HashMap<u32, (u32, u32)> = {
            let w = self.ctx.world.lock().unwrap();
            self.creature_known_spells(card).into_iter().map(|(id, _, total, group)| (id, (total, w.cooldown_remaining(handle, group)))).collect()
        };
        let skills = progress
            .skills
            .iter()
            .filter(|(id, _)| only.is_none_or(|o| o == **id))
            .map(|(id, level)| {
                let (total, remain) = cooldowns.get(id).copied().unwrap_or_default();
                game::SkillInfo {
                    skill_id: *id as i32,
                    base_skill_level: *level,
                    current_skill_level: *level,
                    total_cool_time: total,
                    remain_cool_time: remain,
                }
            })
            .collect();
        self.send(&game::ScSkillList { target: summon_handle(card), modification_type: u8::from(only.is_none()), skills });
    }

    /// 452 : compétences de la créature d'une carte, pour le dos de la carte (451).
    pub fn card_skill_list(&self, card_handle: u32) {
        let skills = self
            .pet_of(card_handle)
            .map(|p| self.creature_progress(p.card).skills.into_iter().map(|(id, level)| (id as i32, level)).collect())
            .unwrap_or_default();
        self.send(&game::ScSkillLevelList { skills });
    }

    /// 402 dont la cible est une créature du joueur.
    pub(crate) async fn learn_creature_skill(&mut self, request: game::CsLearnSkill) -> Result<()> {
        let ctx = self.ctx.clone();
        let Some(pet) = self.in_game.as_ref().and_then(|g| g.pets.iter().find(|p| summon_handle(p.card) == request.target)).cloned() else {
            self.learning_result(false, "Requête d'apprentissage refusée : créature inconnue.");
            return Ok(());
        };
        if request.skill_id <= 0 || request.base_random_skill_id != 0 || request.skill_level <= 0 {
            self.learning_result(false, "Requête d'apprentissage refusée : compétence ou niveau invalide.");
            return Ok(());
        }
        let Some(book) = &ctx.data.skills else {
            self.learning_result(false, "Données d'apprentissage indisponibles.");
            return Ok(());
        };
        let mut progress = self.creature_progress(pet.card);
        let id = request.skill_id as u32;
        let stages = stages(&ctx.data.creatures, &pet, &progress);
        // Cartes : pas d'amélioration enregistrée (ItemInfo.enhance = 0).
        let quote = book.creature_offer(&stages, 0, progress.jp(), &progress.skills, id);
        if i16::from(quote.next) != request.skill_level {
            self.learning_result(false, "Requête d'apprentissage périmée : actualisez le niveau demandé.");
            return Ok(());
        }
        if quote.status != LearnStatus::Ready {
            self.learning_result(false, reason(quote.status));
            return Ok(());
        }
        let cost = quote.cost.expect("offre prête");
        progress.set_jp(progress.jp() - cost);
        progress.skills.insert(id, quote.next);
        // Base d'abord : rien n'est débité ni annoncé si la transaction échoue.
        if let Err(error) = pets::learn_skill(&ctx.chars, pet.card, &progress, id, quote.next).await {
            tracing::warn!(card = pet.card, "apprentissage de créature non sauvegardé : {error:#}");
            self.learning_result(false, "Apprentissage non sauvegardé ; aucun JP débité.");
            return Ok(());
        }
        let jp = progress.jp();
        self.in_game.as_mut().unwrap().creature_progress.insert(pet.card, progress);
        self.send(&game::ScExpUpdate { handle: summon_handle(pet.card), exp: i64::from(pet.exp), jp });
        self.send_creature_skills(pet.card, Some(id));
        self.learning_result(true, &format!("{} apprend la compétence {id} au niveau {} ({cost} JP).", pet.name, quote.next));
        tracing::info!("créature {} (carte {}) : compétence {id} niveau {} pour {cost} JP, reste {jp}", pet.entry, pet.card, quote.next);
        Ok(())
    }

    /// TS_CS_SKILL dont le lanceur est une créature du joueur.
    pub(crate) fn try_cast_creature_spell(&self, req: &game::CsSkill, q: SpellQuote) -> Result<(), Refusal> {
        let g = self.in_game.as_ref().ok_or("Hors du monde.")?;
        let pet = g.pets.iter().find(|p| summon_handle(p.card) == req.caster).ok_or("Demande invalide.")?;
        if ![req.x, req.y, req.z].iter().all(|v| v.is_finite()) {
            return Err("Demande invalide.".into());
        }
        let level = self.creature_progress(pet.card).skills.get(&q.id).copied().unwrap_or(0);
        if req.skill_level == 0 || req.skill_level > level {
            return Err("Compétence non apprise par la créature.".into());
        }
        // Cibles monstres seulement : soins, bénédictions et bascules visent des joueurs ou la créature.
        if !matches!(q.kind, SpellKind::Physical | SpellKind::Magical | SpellKind::Curse) {
            return Err("Compétence de créature pas encore prise en charge.".into());
        }
        let action = self.effect_action(&q)?;
        let known = self.creature_known_spells(pet.card);
        let mut w = self.ctx.world.lock().unwrap();
        match w.summons.get(&req.caster) {
            None => return Err("La créature n'est pas invoquée.".into()),
            Some(s) if s.ridden.is_some() => return Err("Impossible : la créature est montée.".into()),
            Some(_) => {}
        }
        Ok(w.begin_spell(req.caster, req.caster, req.target, q, action, known)?)
    }

    /// Carte renvoyée (207) pour que le client relise ses niveaux de stade (après un 301 ou un niveau).
    pub(crate) fn resend_card(&self, card: u32) {
        if let Some(item) = self.in_game.as_ref().and_then(|g| g.items.iter().find(|i| i.guid == card)).cloned() {
            let info = self.item_info(&item);
            self.send(&game::ScInventory { items: vec![info] });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rz_rappelz::creatures::CreatureDef;

    fn book() -> CreatureBook {
        let form = |id, form, evolve_target| CreatureDef { id, form, evolve_target, skill_trees: [id as i32, 0, 0, 0, 0], ..Default::default() };
        let mut b = CreatureBook::default();
        for c in [form(2901, 1, 2902), form(2902, 2, 2903), form(2903, 3, 0)] {
            b.creatures.insert(c.id, c);
        }
        b
    }

    #[test]
    fn stage_levels_use_recorded_evolution_levels_then_thresholds() {
        let b = book();
        let pet = |entry, level| Pet { card: 1, entry, level, ..Default::default() };
        let none = PetProgress::default();
        assert_eq!(stage_levels(&b, &pet(2901, 12), &none), [12, 0, 0]);
        assert_eq!(stage_levels(&b, &pet(2903, 120), &none), [50, 100, 120]);
        let mut p = PetProgress::default();
        p.set_stage_level(1, 58);
        p.set_stage_level(2, 104);
        assert_eq!(stage_levels(&b, &pet(2903, 120), &p), [58, 104, 120]);
        // Un niveau enregistré ne dépasse jamais le niveau actuel.
        assert_eq!(stage_levels(&b, &pet(2902, 55), &p), [55, 55, 0]);
        let s = stages(&b, &pet(2902, 70), &p);
        assert_eq!(s, vec![CreatureStage { tree: 2901, level: 58 }, CreatureStage { tree: 2902, level: 70 }]);
    }
}
