//! Apprivoisement (docs/re/taming_protocol.md) : les compétences 4003 / 4004 (effet 603) charment
//! un monstre dont `Monster.taming_id` désigne une créature. Le lanceur doit avoir dans son sac une
//! carte vierge de cette créature (objet `Creature.card_id`, sans créature liée).
//!
//! FIRE pose le charme : TS_SC_TAMING_INFO mode 0 autour du monstre et `@PARTY TAMING_START|nom`
//! pour le lanceur. Le monstre attaque alors le lanceur. À la mort du monstre, quel que soit le
//! tueur, la chance `taming_percentage` + bonus de la compétence décide [D] :
//! - réussite : mode 2, `TAMING_SUCCESS|créature`, la carte reçoit la créature au niveau 1 ;
//! - échec : mode 3, `TAMING_FAILED|créature`, la carte reste vierge [D].
//!
//! Le charme est levé (mode 1) si le lanceur part ou meurt, si le monstre abandonne le combat, si
//! la carte quitte le sac ou au bout de `TIMEOUT`.

use std::collections::HashMap;

use rz_proto::msg::Message;
use rz_proto::msg_game::{taming_mode, ScTamingInfo};
use rz_proto::party_text::{self, Taming as Outcome};

use crate::world::{World, WorldEvent};

/// Codes RESULT d'incantation affichés par le client (FUN_009e30f0) [O].
pub mod refusal {
    /// Texte 7925 : « L'apprivoisement est déjà en cours. »
    pub const ALREADY_TAMING: u16 = 70;
    /// Texte 7922 : « Cette créature ne peut être apprivoisée. »
    pub const NOT_TAMABLE: u16 = 90;
    /// Texte 743 : « Vous êtes déjà en train d'apprivoiser ce monstre. »
    pub const SAME_TARGET: u16 = 91;
    /// Texte 7923 : « Cette créature est déjà engagée dans un combat… »
    pub const IN_COMBAT: u16 = 92;
    /// Texte 7926 : « Vous ne possédez pas la carte correspondante à cette créature… »
    pub const NO_CARD: u16 = 93;
}

/// Cartes d'Appropriation de l'âme (540200..540204) : leur règle n'est pas connue.
const SOUL_CARDS: std::ops::RangeInclusive<u32> = 540_200..=540_204;
/// Durée maximale du charme, en centièmes [D].
pub const TIMEOUT: u32 = 6_000;

/// Charme en cours sur un monstre.
#[derive(Clone, Debug)]
pub struct Taming {
    pub tamer: u32,
    pub guid: u32,
    /// Guid de l'objet carte réservé.
    pub card: u32,
    pub creature: u32,
    pub creature_name: String,
    /// Chance de réussite, 0..1.
    pub chance: f32,
    pub since: u32,
}

/// Monstre → charme.
pub type Tamings = HashMap<u32, Taming>;

/// Ce que FIRE doit poser.
#[derive(Clone, Debug)]
pub struct Request {
    pub card: u32,
    pub creature: u32,
    pub creature_name: String,
    /// Bonus de la compétence (v1 + L·v2).
    pub bonus: f32,
}

impl World {
    /// Contrôles avant l'incantation. `blank` : cartes vierges du sac (guid, entry) ; `card_of` :
    /// objet carte d'une créature. Renvoie (carte, créature) ou le code d'erreur du client.
    pub(crate) fn taming_check(
        &self,
        tamer: u32,
        target: u32,
        blank: &[(u32, u32)],
        card_of: impl Fn(u32) -> Option<u32>,
    ) -> Result<(u32, u32), u16> {
        let m = self.monsters.get(&target).filter(|m| m.alive() && m.info.taming_id != 0).ok_or(refusal::NOT_TAMABLE)?;
        if let Some((&mh, _)) = self.tamings.iter().find(|(_, t)| t.tamer == tamer) {
            return Err(if mh == target { refusal::SAME_TARGET } else { refusal::ALREADY_TAMING });
        }
        if self.tamings.contains_key(&target) {
            return Err(refusal::ALREADY_TAMING);
        }
        if m.target.is_some() || m.hp < m.info.hp {
            return Err(refusal::IN_COMBAT);
        }
        let creature = m.info.taming_id;
        let card = card_of(creature).filter(|c| *c != 0 && !SOUL_CARDS.contains(c)).ok_or(refusal::NO_CARD)?;
        let held = blank.iter().filter(|(_, entry)| *entry == card).map(|(guid, _)| *guid).min().ok_or(refusal::NO_CARD)?;
        Ok((held, creature))
    }

    /// FIRE : pose le charme si le monstre est toujours libre. Faux sinon (ni coût ni recharge).
    pub(crate) fn start_taming(&mut self, tamer: u32, guid: u32, target: u32, r: &crate::taming::Request) -> bool {
        let now = self.now();
        let Some(m) = self.monsters.get_mut(&target) else { return false };
        let busy = self.tamings.contains_key(&target) || self.tamings.values().any(|t| t.tamer == tamer || t.card == r.card);
        if !m.alive() || m.info.taming_id != r.creature || busy || m.target.is_some() || m.hp < m.info.hp {
            return false;
        }
        // Le monstre charmé se retourne contre son dompteur [D].
        m.target = Some(tamer);
        let chance = (m.info.taming_chance + r.bonus).clamp(0.0, 1.0);
        let monster_name = m.info.name.clone();
        self.tamings.insert(
            target,
            Taming { tamer, guid, card: r.card, creature: r.creature, creature_name: r.creature_name.clone(), chance, since: now },
        );
        self.taming_info(target, tamer, taming_mode::START);
        self.send_to(tamer, party_text::system(party_text::taming(Outcome::Start, &monster_name)).to_packet());
        self.wake(target);
        true
    }

    /// Monstre tué : tirage du résultat.
    pub(crate) fn resolve_taming(&mut self, target: u32) {
        let Some(t) = self.tamings.remove(&target) else { return };
        let success = rand::random::<f32>() < t.chance;
        let (mode, outcome) = if success { (taming_mode::SUCCESS, Outcome::Success) } else { (taming_mode::FAILED, Outcome::Failed) };
        self.taming_info(target, t.tamer, mode);
        self.send_to(t.tamer, party_text::system(party_text::taming(outcome, &t.creature_name)).to_packet());
        if success {
            if let Some(p) = self.players.get(&t.tamer).filter(|p| p.guid == t.guid) {
                let _ = p.events.send(WorldEvent::Tamed { card: t.card, creature: t.creature, name: t.creature_name });
            }
        }
    }

    /// Lève le charme (mode 1) sans résultat.
    pub(crate) fn cancel_taming(&mut self, target: u32) {
        if let Some(t) = self.tamings.remove(&target) {
            self.taming_info(target, t.tamer, taming_mode::CANCEL);
        }
    }

    /// Charme réservant cette carte : levé (carte partie du sac).
    pub(crate) fn taming_card_gone(&mut self, card: u32) {
        let held: Vec<u32> = self.tamings.iter().filter(|(_, t)| t.card == card).map(|(m, _)| *m).collect();
        held.into_iter().for_each(|m| self.cancel_taming(m));
    }

    /// Charmes du joueur qui quitte le monde.
    pub(crate) fn taming_logout(&mut self, tamer: u32) {
        let held: Vec<u32> = self.tamings.iter().filter(|(_, t)| t.tamer == tamer).map(|(m, _)| *m).collect();
        held.into_iter().for_each(|m| self.cancel_taming(m));
    }

    /// Dompteur absent ou mort, monstre qui abandonne ou réapparu, délai écoulé.
    pub(crate) fn tick_tamings(&mut self, now: u32) {
        let lapsed: Vec<u32> = self
            .tamings
            .iter()
            .filter(|(mh, t)| {
                let tamer_ok = self.players.get(&t.tamer).is_some_and(|p| p.guid == t.guid && p.hp > 0);
                let monster_ok = self.monsters.get(mh).is_some_and(|m| m.alive() && m.target.is_some());
                !tamer_ok || !monster_ok || now.saturating_sub(t.since) >= TIMEOUT
            })
            .map(|(m, _)| *m)
            .collect();
        lapsed.into_iter().for_each(|m| self.cancel_taming(m));
    }

    /// TS_SC_TAMING_INFO pour ceux qui voient le monstre, et le dompteur dans tous les cas.
    fn taming_info(&self, target: u32, tamer: u32, mode: u8) {
        let packet = ScTamingInfo { mode, tamer, target }.to_packet();
        self.broadcast_around(target, &packet, false);
        if self.players.get(&tamer).is_some_and(|p| !p.visible.contains(&target)) {
            self.send_to(tamer, packet);
        }
    }
}
