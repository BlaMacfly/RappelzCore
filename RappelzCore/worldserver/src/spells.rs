//! Compétences actives (docs/re/skill_protocol.md) : dégâts (cible unique, zone, coups multiples),
//! soins, états, invocation, création d'objets par une créature (summon_protocol.md §20).
//!
//! Soins et bénédictions visent des joueurs et des créatures invoquées : la cible, le maître de
//! la créature, la créature et son maître, ou les alliés d'une zone, selon `target` et les
//! drapeaux de la compétence (summon_protocol.md §21).
//!
//! Déroulement : contrôles → CASTING si la compétence a une incantation → FIRE, qui applique le
//! coût et l'effet et démarre la recharge. Un mouvement, une annulation ou une condition perdue
//! donne CANCEL, sans coût ni recharge. Les restaurations de PM restent dans `casting.rs`.
//!
//! Valeur avant défense = formule d'info-bulle du client, avec l'attaque envoyée dans
//! TS_SC_STAT_INFO. Défense et ±10 % : règle provisoire du combat de base (absente du client).
//!
//! Le lanceur est un joueur ou une créature invoquée (TS_CS_SKILL avec le handle de la créature,
//! docs/re/summon_protocol.md §19) : la créature est vue par son maître, qui reçoit ses refus et
//! ses recharges et touche la récompense. Le client ne remet TS_SC_RESULT qu'au personnage : une
//! demande de créature n'en reçoit pas, et son refus passe par un CASTING en erreur.

use rz_database::pets::Pet;
use rz_proto::msg::{self, Message};
use rz_proto::msg_game::{self as game, id as gid, skill_hit, skill_type};
use rz_proto::{RawPacket, Writer};
use rz_rappelz::spells::{Allies, Area, Reach, SpellKind, SpellQuote};
use rz_rappelz::spells::StateQuote;
use rz_rappelz::states::{Stat, StateDef};

use crate::session::Session;
use crate::summons::summon_handle;
use crate::world::World;

/// Marge de portée (rayons du lanceur et de la cible, latence), comme le combat de base [D].
const RANGE_SLACK: f32 = 45.0;
/// Portée d'attaque quand `cast_range` = −1 [D].
const MELEE_RANGE: f32 = 24.0;
/// db_creature `attack_range` : centièmes d'unité de portée × 12, comme STAT_INFO +0x47 [D].
pub(crate) const RANGE_UNIT_PER_POINT: f32 = 12.0 / 100.0;
/// Bénéficiaires d'un soin ou d'une bénédiction de zone au plus, par FIRE [D].
const MAX_ALLIES: usize = 50;

#[derive(Clone, Debug)]
pub(crate) enum Action {
    Effect,
    State(StateDef),
    Summon { pet: Pet, run_speed: f32, attack_range: f32 },
    Unsummon { card: u32 },
    Taming(crate::taming::Request),
}

/// Refus d'une demande de compétence : message du serveur, ou code affiché par le client.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    Text(&'static str),
    /// Code RESULT de CASTING (FUN_009e30f0).
    Code(u16),
}

impl From<&'static str> for Refusal {
    fn from(text: &'static str) -> Self {
        Refusal::Text(text)
    }
}

/// Compétence apprise : (id, niveau, recharge totale, clé de recharge).
pub(crate) type Known = (u32, u8, u32, u32);

/// Refus de `begin_spell` qui ont un code d'incantation affiché par le client.
pub(crate) const COOL_TIME_TEXT: &str = "Compétence en recharge.";
pub(crate) const NOT_ENOUGH_MP_TEXT: &str = "PM insuffisants.";

/// Codes CASTING (skill_protocol.md §2.2) [O].
pub(crate) mod casting_error {
    /// Texte 305.
    pub const NOT_ENOUGH_MP: u16 = 21;
    /// Texte 335.
    pub const COOL_TIME: u16 = 22;
    /// Aucun texte ni relance (≠ 2, TOO_FAR) : la machine d'état se libère seulement [O].
    pub const SILENT: u16 = rz_proto::msg::result::ACCESS_DENIED;
}

/// Code CASTING d'un refus en texte, s'il en a un : le client affiche alors son propre texte.
pub(crate) fn casting_code(why: &str) -> Option<u16> {
    match why {
        COOL_TIME_TEXT => Some(casting_error::COOL_TIME),
        NOT_ENOUGH_MP_TEXT => Some(casting_error::NOT_ENOUGH_MP),
        _ => None,
    }
}

/// Lanceur d'une compétence : joueur, ou créature invoquée vivante et non montée.
#[derive(Clone, Copy, Debug)]
struct Caster {
    x: f32,
    y: f32,
    z: f32,
    layer: u8,
    hp: i32,
    mp: i32,
    moving: bool,
    attacking: bool,
    /// Portée d'une compétence sans `cast_range` (−1) : portée d'attaque du lanceur [O, FUN_006d1cc0].
    melee: f32,
    /// Joueur qui voit pour lui : lui-même, ou le maître de la créature.
    viewer: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct PendingSpell {
    guid: u32,
    target: u32,
    position: (f32, f32, f32, u8),
    end: u64,
    quote: SpellQuote,
    action: Action,
    known: Vec<Known>,
}

fn casting_payload(duration: u32) -> Vec<u8> {
    casting_error_payload(duration, 0)
}

/// CASTING +0x30 durée, +0x34 erreur : une erreur non nulle affiche son texte et abandonne [O].
fn casting_error_payload(duration: u32, error: u16) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(duration).u16(error).zeros(3);
    w.finish(0).body
}

/// Queue FIRE : par vagues (premier coup sur chaque cible, deuxième coup…), ordre attendu par les
/// coups d'arme continus ; le dernier impact de chaque cible porte ses PV finaux.
fn fire_hits(hits: &[Vec<game::SkillDamageHit>], q: &SpellQuote) -> Vec<u8> {
    let waves = (0..usize::from(q.hits)).flat_map(|k| hits.iter().filter_map(move |h| h.get(k).cloned()));
    let (target_count, fire_count) = q.fire_counts(hits.len());
    game::ScSkill::fire_payload(false, 0.0, target_count, fire_count, &waves.collect::<Vec<_>>())
}

/// Impact RESULT (10 octets) : succès, genre 10 = état ajouté [O].
fn state_payload(target: u32, success: bool) -> Vec<u8> {
    result_payload(target, success, 10)
}

fn result_payload(target: u32, success: bool, kind: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.bool(false).f32(0.0).u8(1).u8(1).u16(1).u8(skill_hit::RESULT).u32(target).bool(success).i32(kind);
    w.finish(0).body
}

/// Impact d'un soin (ADD_HP, 13 octets) ou d'une bénédiction (RESULT, 10 octets, genre 10) [O].
#[derive(Clone, Copy, Debug)]
enum AllyHit {
    Heal { target: u32, hp: i32, amount: i32 },
    State { target: u32, landed: bool },
}

/// Queue FIRE d'un soin ou d'une bénédiction : un impact par bénéficiaire, compteurs selon l'étape.
fn ally_payload(q: &SpellQuote, hits: &[AllyHit]) -> Vec<u8> {
    let (target_count, fire_count) = q.fire_counts(hits.len());
    let mut w = Writer::new();
    w.bool(false).f32(0.0).u8(target_count).u8(fire_count).u16(hits.len() as u16);
    for hit in hits {
        match *hit {
            AllyHit::Heal { target, hp, amount } => w.u8(skill_hit::ADD_HP).u32(target).i32(hp).i32(amount),
            AllyHit::State { target, landed } => w.u8(skill_hit::RESULT).u32(target).bool(landed).i32(10),
        };
    }
    w.finish(0).body
}

impl World {
    fn caster(&self, handle: u32) -> Option<Caster> {
        let now = self.now();
        if let Some(p) = self.players.get(&handle) {
            let (x, y) = p.motion.position(now);
            let moving = !p.motion.remaining_points(now).is_empty();
            return Some(Caster {
                x,
                y,
                z: p.z,
                layer: p.layer,
                hp: p.hp,
                mp: p.mp,
                moving,
                attacking: p.attack_target.is_some(),
                melee: MELEE_RANGE,
                viewer: handle,
            });
        }
        let s = self.summons.get(&handle).filter(|s| s.ridden.is_none())?;
        let (x, y) = s.motion.position(now);
        let moving = !s.motion.remaining_points(now).is_empty();
        Some(Caster {
            x,
            y,
            z: 0.0,
            layer: s.layer,
            hp: s.hp,
            mp: s.mp,
            moving,
            attacking: s.attack_target.is_some(),
            melee: s.attack_range,
            viewer: s.master,
        })
    }

    /// Joueur qui reçoit les refus, recharges et récompenses du lanceur.
    pub(crate) fn caster_owner(&self, handle: u32) -> u32 {
        self.summons.get(&handle).map_or(handle, |s| s.master)
    }

    fn spell_event(&self, caster: u32, c: &PendingSpell, skill_type: u8, mp_cost: i32, payload: Vec<u8>) -> Option<RawPacket> {
        let p = self.caster(caster)?;
        let (x, y, z, layer) = c.position;
        Some(
            game::ScSkill {
                skill_id: c.quote.id as u16,
                skill_level: c.quote.level,
                caster,
                target: c.target,
                x,
                y,
                z,
                layer,
                skill_type,
                hp_cost: 0,
                mp_cost,
                caster_hp: p.hp.max(0),
                caster_mp: p.mp.max(0),
                payload,
            }
            .to_packet(),
        )
    }

    /// Cible encore valable : vivante, visible, sur la même couche et à portée.
    fn spell_target_ok(&self, caster: u32, target: u32, q: &SpellQuote) -> bool {
        let Some(p) = self.caster(caster) else { return false };
        let now = self.now();
        let position = match q.kind {
            SpellKind::Summon | SpellKind::Unsummon => return true,
            // Sans cible à choisir, le client vise la créature elle-même (FUN_006c6f40) [O].
            SpellKind::CreateItem => return target == caster,
            // Joueur ou créature admis par les drapeaux ; 101 : le maître de la créature qui lance.
            SpellKind::Heal | SpellKind::Bless => {
                let Some(a) = q.allies else { return false };
                let fits = match a.reach {
                    Reach::Master => target != caster && target == self.caster_owner(caster),
                    _ => q.self_only || self.ally_fits(caster, target, &a),
                };
                match self.ally_spot(target, now).filter(|t| fits && t.2 == p.layer) {
                    Some((x, y, _)) => (x, y),
                    None => return false,
                }
            }
            SpellKind::Toggle => match self.players.get(&target).filter(|t| t.hp > 0 && t.layer == p.layer) {
                Some(t) => t.motion.position(now),
                None => return false,
            },
            SpellKind::Physical | SpellKind::Magical | SpellKind::Curse | SpellKind::Taming => match self.monsters.get(&target).filter(|m| m.alive()) {
                Some(m) => m.motion.position(now),
                None => return false,
            },
        };
        if q.self_only {
            return target == caster;
        }
        let range = q.range.unwrap_or(p.melee) + RANGE_SLACK;
        self.can_see(p.viewer, target, now) && ((p.x - position.0).powi(2) + (p.y - position.1).powi(2)).sqrt() <= range
    }

    /// Monstres visibles (par `viewer`) dans la zone, la cible principale d'abord puis du plus
    /// proche au plus lointain.
    fn area_targets(&self, viewer: u32, target: u32, area: Area) -> Vec<u32> {
        let now = self.now();
        let Some((x, y)) = self.monsters.get(&target).map(|m| m.motion.position(now)) else { return Vec::new() };
        let mut found: Vec<(f32, u32)> = self
            .monsters
            .iter()
            .filter(|(h, m)| m.alive() && self.can_see(viewer, **h, now))
            .map(|(h, m)| {
                let p = m.motion.position(now);
                (if *h == target { -1.0 } else { ((p.0 - x).powi(2) + (p.1 - y).powi(2)).sqrt() }, *h)
            })
            .filter(|(d, _)| *d <= area.radius)
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        found.into_iter().take(usize::from(area.max_targets)).map(|(_, h)| h).collect()
    }

    /// Joueur ou créature invoquée vivante : position et couche.
    fn ally_spot(&self, handle: u32, now: u32) -> Option<(f32, f32, u8)> {
        if let Some(p) = self.players.get(&handle) {
            let (x, y) = p.motion.position(now);
            return (p.hp > 0).then_some((x, y, p.layer));
        }
        let s = self.summons.get(&handle).filter(|s| s.hp > 0)?;
        let (x, y) = s.motion.position(now);
        Some((x, y, s.layer))
    }

    /// Bénéficiaire admis par les drapeaux de la compétence [D, summon_protocol.md §21] :
    /// personnage (`tf_avatar`) ou créature (`tf_summon`), puis même maître que le lanceur
    /// (`uf_self`), groupe de ce maître (`uf_party`) ou autres (`uf_neutral`).
    fn ally_fits(&self, caster: u32, handle: u32, a: &Allies) -> bool {
        let kind = if self.summons.contains_key(&handle) { a.creatures } else { a.players && self.players.contains_key(&handle) };
        if !kind {
            return false;
        }
        let (mine, theirs) = (self.caster_owner(caster), self.caster_owner(handle));
        if mine == theirs {
            return a.own;
        }
        let guid = |h: u32| self.players.get(&h).map(|p| p.guid);
        let party = match (guid(mine), guid(theirs)) {
            (Some(m), Some(t)) => self.parties.group(m).is_some_and(|g| g.members.iter().any(|x| x.guid == t)),
            _ => false,
        };
        if party { a.party } else { a.others }
    }

    /// Bénéficiaires au FIRE, la cible de la demande d'abord. Zone : centrée sur la cible (le
    /// lanceur s'il n'y a pas de cible à choisir), alliés vus par le maître, du plus proche au
    /// plus lointain.
    fn recipients(&self, caster: u32, target: u32, q: &SpellQuote) -> Vec<u32> {
        let Some(a) = q.allies else { return Vec::new() };
        let now = self.now();
        let master = self.caster_owner(caster);
        match a.reach {
            Reach::Target | Reach::Master => vec![target],
            // Le maître s'il est en vie et voit sa créature [D].
            Reach::CasterAndMaster => {
                let mut found = vec![caster];
                if master != caster && self.ally_spot(master, now).is_some() && self.can_see(master, caster, now) {
                    found.push(master);
                }
                found
            }
            Reach::Zone { radius } => {
                let Some((x, y, layer)) = self.ally_spot(target, now) else { return Vec::new() };
                let mut found: Vec<(f32, u32)> = self
                    .players
                    .keys()
                    .chain(self.summons.keys())
                    .copied()
                    .filter(|h| (*h == caster || self.can_see(master, *h, now)) && self.ally_fits(caster, *h, &a))
                    .filter_map(|h| {
                        let (hx, hy, hl) = self.ally_spot(h, now)?;
                        let d = if h == target { -1.0 } else { ((hx - x).powi(2) + (hy - y).powi(2)).sqrt() };
                        (hl == layer && d <= radius).then_some((d, h))
                    })
                    .collect();
                found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                found.into_iter().take(MAX_ALLIES).map(|(_, h)| h).collect()
            }
        }
    }

    /// Rend des PV (ou des PM) à un joueur ou à une créature invoquée vivante, sans dépasser le
    /// maximum : (gain, valeur finale).
    pub(crate) fn add_vital(&mut self, handle: u32, hp: bool, amount: i32) -> Option<(i32, i32)> {
        let add = |current: &mut i32, max: i32| {
            let before = *current;
            *current = current.saturating_add(amount.max(0)).min(max).max(before);
            (*current - before, *current)
        };
        if let Some(t) = self.players.get_mut(&handle).filter(|t| t.hp > 0) {
            let done = if hp { add(&mut t.hp, t.max_hp) } else { add(&mut t.mp, t.max_mp) };
            (t.enter.creature.hp, t.enter.creature.mp) = (t.hp, t.mp);
            return Some(done);
        }
        let s = self.summons.get_mut(&handle).filter(|s| s.hp > 0)?;
        Some(if hp { add(&mut s.hp, s.max_hp) } else { add(&mut s.mp, s.max_mp) })
    }

    /// 509 d'un joueur ou d'une créature invoquée ; `shown` ≠ 0 affiche ce montant.
    pub(crate) fn vitals_of(&self, handle: u32, shown: i32) -> Option<RawPacket> {
        if let Some(t) = self.players.get(&handle) {
            return Some(World::hpmp_packet(handle, t.hp, t.max_hp, t.mp, t.max_mp, shown));
        }
        let s = self.summons.get(&handle)?;
        Some(World::hpmp_packet(handle, s.hp, s.max_hp, s.mp, s.max_mp, shown))
    }

    /// Fiche de la créature chez son maître : 509, qu'il la voie ou non (§19) [O].
    pub(crate) fn refresh_card(&self, handle: u32) {
        if let (Some(master), Some(packet)) = (self.summons.get(&handle).map(|s| s.master), self.vitals_of(handle, 0)) {
            self.send_to(master, packet);
        }
    }

    /// 509 avec le montant, pour qui voit le joueur ou la créature (et le maître de celle-ci).
    fn show_vitals(&self, handle: u32, shown: i32) {
        let Some(packet) = self.vitals_of(handle, shown) else { return };
        self.broadcast_around(handle, &packet, true);
        if let Some(master) = self.summons.get(&handle).map(|s| s.master) {
            self.to_master(master, handle, packet);
        }
    }

    pub(crate) fn begin_spell(
        &mut self,
        handle: u32,
        guid: u32,
        target: u32,
        mut q: SpellQuote,
        action: Action,
        known: Vec<Known>,
    ) -> Result<(), &'static str> {
        let now = self.cast_clock();
        // Éteindre une bascule : immédiat et gratuit (la recharge locale part à chaque FIRE).
        let off = q.kind == SpellKind::Toggle && self.toggle_active(handle, q.id);
        if off {
            (q.mp, q.cast) = (0, 0);
        }
        self.cast_cooldowns.retain(|_, end| *end > now);
        // `guid` : personnage du joueur, ou handle de la créature (clé de ses recharges).
        if self.players.get(&handle).is_some_and(|p| p.guid != guid) {
            return Err("Hors du monde.");
        }
        let p = self.caster(handle).ok_or("Hors du monde.")?;
        if p.hp <= 0 {
            return Err(if p.viewer == handle { "Vous êtes mort." } else { "La créature est morte." });
        }
        if p.mp < q.mp {
            return Err(NOT_ENOUGH_MP_TEXT);
        }
        if self.casts.contains_key(&handle) || self.spells.contains_key(&handle) {
            return Err("Une compétence est déjà en cours.");
        }
        if (!off && self.cast_cooldowns.contains_key(&(guid, q.group))) || self.cast_cooldowns.len() >= 8192 {
            return Err(COOL_TIME_TEXT);
        }
        if q.cast > 0 && p.moving {
            return Err("Impossible en se déplaçant.");
        }
        // 101 : le maître de la créature, quelle que soit la cible de la demande [D].
        let target = if q.allies.is_some_and(|a| a.reach == Reach::Master) { self.caster_owner(handle) } else { target };
        if !self.spell_target_ok(handle, target, &q) {
            return Err("Cible invalide ou hors de portée.");
        }
        let position = (p.x, p.y, p.z, p.layer);
        let pending = PendingSpell { guid, target, position, end: now + u64::from(q.cast), quote: q, action, known };
        if q.cast == 0 {
            self.fire_spell(handle, pending);
            return Ok(());
        }
        self.stop_attacking(handle);
        if let Some(packet) = self.spell_event(handle, &pending, skill_type::CASTING, 0, casting_payload(q.cast)) {
            self.broadcast_around(handle, &packet, true);
        }
        self.spells.insert(handle, pending);
        Ok(())
    }

    fn stop_attacking(&mut self, handle: u32) {
        if let Some(p) = self.players.get_mut(&handle) {
            p.attack_target = None;
        } else if let Some(s) = self.summons.get_mut(&handle) {
            s.attack_target = None;
        }
    }

    /// Refus affiché par le client : CASTING avec erreur (lanceur de la demande), au joueur seul.
    pub(crate) fn cast_refused(&self, handle: u32, req: &game::CsSkill, error: u16) {
        let packet = game::ScSkill {
            skill_id: req.skill_id,
            skill_level: req.skill_level,
            caster: req.caster,
            target: req.target,
            x: req.x,
            y: req.y,
            z: req.z,
            layer: req.layer,
            skill_type: skill_type::CASTING,
            hp_cost: 0,
            mp_cost: 0,
            // −1 : PV / PM du lanceur inchangés (§2).
            caster_hp: -1,
            caster_mp: -1,
            payload: casting_error_payload(0, error),
        }
        .to_packet();
        self.send_to(handle, packet);
    }

    pub(crate) fn cancel_spell(&mut self, handle: u32) {
        let Some(c) = self.spells.remove(&handle) else { return };
        if let Some(packet) = self.spell_event(handle, &c, skill_type::CANCEL, 0, vec![0; 9]) {
            self.broadcast_around(handle, &packet, true);
        }
    }

    /// Joueur en train d'invoquer la créature de cette carte.
    pub(crate) fn summoning(&self, card: u32) -> Option<u32> {
        self.spells.iter().find(|(_, c)| matches!(&c.action, Action::Summon { pet, .. } if pet.card == card)).map(|(h, _)| *h)
    }

    pub(crate) fn tick_spells(&mut self) {
        let now = self.cast_clock();
        let mut handles: Vec<u32> = self.spells.keys().copied().collect();
        handles.sort_by_key(|h| (self.spells[h].end, *h));
        for h in handles {
            let Some(c) = self.spells.get(&h) else { continue };
            let valid = self.players.get(&h).is_none_or(|p| p.guid == c.guid)
                && self.caster(h).is_some_and(|p| {
                    p.hp > 0
                        && p.layer == c.position.3
                        && p.mp >= c.quote.mp
                        && !p.attacking
                        && (p.x - c.position.0).abs() < 0.01
                        && (p.y - c.position.1).abs() < 0.01
                })
                && self.spell_target_ok(h, c.target, &c.quote);
            if !valid {
                self.cancel_spell(h);
            } else if now >= c.end {
                let c = self.spells.remove(&h).unwrap();
                self.fire_spell(h, c);
            }
        }
    }

    fn fire_spell(&mut self, handle: u32, c: PendingSpell) {
        let now = self.cast_clock();
        let q = c.quote;
        // L'invocation peut échouer (déjà présente, limite) : ni coût ni recharge dans ce cas.
        let done = match &c.action {
            Action::Effect | Action::State(_) => true,
            Action::Summon { pet, run_speed, attack_range } => self.summon(handle, pet, *run_speed, *attack_range),
            Action::Unsummon { card } => self.unsummon(summon_handle(*card)),
            Action::Taming(r) => self.start_taming(handle, c.guid, c.target, r),
        };
        if !done {
            if let Some(packet) = self.spell_event(handle, &c, skill_type::CANCEL, 0, vec![0; 9]) {
                self.broadcast_around(handle, &packet, true);
            }
            let why = if matches!(c.action, Action::Taming(_)) { "Apprivoisement impossible." } else { "Invocation impossible." };
            self.notify(handle, why);
            return;
        }
        if let Some(p) = self.players.get_mut(&handle) {
            p.mp = (p.mp - q.mp).max(0);
            p.enter.creature.mp = p.mp;
            p.last_combat = now as u32;
        } else if let Some(s) = self.summons.get_mut(&handle) {
            s.mp = (s.mp - q.mp).max(0);
            s.last_combat = now as u32;
        }
        let owner = self.caster_owner(handle);
        let power = self.power_of(handle, q.kind != SpellKind::Physical);
        let level_now = self.now();
        let mut killed = Vec::new();
        // États à poser, après FIRE (le client attend 505 ensuite).
        let mut posed = Vec::new();
        // Vitaux finaux des cibles, pour ceux qui les voient sans voir le lanceur.
        let mut vitals = Vec::new();
        // Soignés : (bénéficiaire, gain).
        let mut healed = Vec::new();
        let state = match (&c.action, q.state) {
            (Action::State(def), Some(s)) => Some((s, def.clone())),
            _ => None,
        };
        let lands = |s: &Option<(StateQuote, StateDef)>| s.as_ref().is_some_and(|(s, _)| rand::random::<f32>() * 100.0 < s.chance);
        let payload = match q.kind {
            SpellKind::Physical | SpellKind::Magical => {
                let physical = q.kind == SpellKind::Physical;
                let nominal = q.nominal(power, 0);
                let targets = match q.area {
                    // Les compteurs de FIRE tiennent sur un octet.
                    Some(area) => {
                        let most = area.max_targets.min(255 / q.hits.max(1));
                        self.area_targets(owner, c.target, Area { max_targets: most, ..area })
                    }
                    None => vec![c.target],
                };
                let mut hits = vec![Vec::new(); targets.len()];
                for (n, &target) in targets.iter().enumerate() {
                    let mods = self.mods(target);
                    let m = self.monsters.get_mut(&target).unwrap();
                    let defence = if physical {
                        mods.apply(Stat::Defence, m.info.defence)
                    } else {
                        mods.apply(Stat::MagicDefence, m.info.magic_defence)
                    };
                    let mut total = 0;
                    // Chaque coup porte : les PV annoncés décroissent d'un impact à l'autre.
                    for _ in 0..q.hits {
                        let damage = crate::world::roll_damage(nominal, defence);
                        m.hp = (m.hp - damage).max(0);
                        total += damage;
                        hits[n].push(game::SkillDamageHit {
                            hit_type: if physical { skill_hit::DAMAGE } else { skill_hit::MAGIC_DAMAGE },
                            target,
                            target_hp: m.hp,
                            damage,
                            ..Default::default()
                        });
                    }
                    m.target.get_or_insert(handle);
                    vitals.push((target, World::hpmp_packet(target, m.hp, m.info.hp, m.info.mp, m.info.mp, -total)));
                    if m.hp == 0 {
                        killed.push(target);
                    } else if lands(&state) {
                        posed.push(target);
                    }
                }
                fire_hits(&hits, &q)
            }
            // Montant selon les PV max de chaque bénéficiaire.
            SpellKind::Heal => {
                let mut hits = Vec::new();
                for target in self.recipients(handle, c.target, &q) {
                    let max = self.players.get(&target).map(|t| t.max_hp).or_else(|| self.summons.get(&target).map(|s| s.max_hp)).unwrap_or(0);
                    let Some((amount, hp)) = self.add_vital(target, true, q.nominal(power, max)) else { continue };
                    healed.push((target, amount));
                    hits.push(AllyHit::Heal { target, hp, amount });
                    if lands(&state) {
                        posed.push(target);
                    }
                }
                ally_payload(&q, &hits)
            }
            SpellKind::Bless => {
                let mut hits = Vec::new();
                for target in self.recipients(handle, c.target, &q) {
                    let landed = lands(&state);
                    if landed {
                        posed.push(target);
                    }
                    hits.push(AllyHit::State { target, landed });
                }
                ally_payload(&q, &hits)
            }
            SpellKind::Curse => {
                if lands(&state) {
                    posed.push(c.target);
                }
                if let Some(m) = self.monsters.get_mut(&c.target) {
                    m.target.get_or_insert(handle);
                }
                state_payload(c.target, !posed.is_empty())
            }
            // Genre 0 : sans message, 505 nomme déjà l'état ajouté ou retiré.
            SpellKind::Toggle => result_payload(c.target, true, 0),
            // Le charme est annoncé par TS_SC_TAMING_INFO ; l'impact ne porte aucun message [D].
            SpellKind::Taming => result_payload(c.target, true, 0),
            // Création : aucun impact ; les objets arrivent par l'inventaire (207 / 255 / 254).
            SpellKind::Summon | SpellKind::Unsummon | SpellKind::CreateItem => game::ScSkill::fire_payload(false, 0.0, 0, 1, &[]),
        };
        // Recharge commune : totaux et restes des compétences apprises du même groupe.
        if q.cooldown > 0 {
            self.cast_cooldowns.insert((c.guid, q.group), now + u64::from(q.cooldown));
        }
        let skills: Vec<game::SkillInfo> = c
            .known
            .iter()
            .filter(|k| k.3 == q.group)
            .map(|(id, level, total, group)| game::SkillInfo {
                skill_id: *id as i32,
                base_skill_level: *level,
                current_skill_level: *level,
                total_cool_time: *total,
                remain_cool_time: self.cooldown_remaining(c.guid, *group),
            })
            .collect();
        let list = (!skills.is_empty()).then(|| game::ScSkillList { target: handle, modification_type: 0, skills }.to_packet());
        // Créature : un 403 reçu après le FIRE efface l'horloge de recharge (verrou intact). Le 403 part
        // donc avant ; avec reste = total, l'horloge part du FIRE comme avec un reste nul [O, §19].
        let creature = owner != handle;
        if let (true, Some(list)) = (creature, &list) {
            self.send_to(owner, list.clone());
        }
        if let Some(packet) = self.spell_event(handle, &c, skill_type::FIRE, q.mp, payload) {
            self.broadcast_around(handle, &packet, true);
        }
        // Soin non joué par le client (301, 401 à plusieurs cibles, §3.4) : 509 avec le montant pour
        // tous, et pour le lanceur, dont la file PV ne serait jamais vidée (§3.3). Soin joué : 509
        // pour qui ne voit pas le lanceur, et fiche de créature du maître.
        if q.heals_played(healed.len()) {
            for &(target, amount) in &healed {
                if let Some(packet) = self.vitals_of(target, amount) {
                    vitals.push((target, packet));
                }
                self.refresh_card(target);
            }
        } else if !healed.is_empty() {
            for &(target, amount) in &healed {
                self.show_vitals(target, amount);
            }
            if !healed.iter().any(|h| h.0 == handle) {
                self.show_vitals(handle, 0);
            }
        }
        // Le sac appartient à la session du maître : elle crée les objets, en base d'abord.
        if let (Some(creation), Some(p)) = (q.creation, self.players.get(&owner)) {
            let _ = p.events.send(crate::world::WorldEvent::Created { skill: q.id, creation });
        }
        if matches!(q.kind, SpellKind::Physical | SpellKind::Magical) {
            for (target, _) in &vitals {
                self.wake(*target);
            }
        }
        if let (Some((s, def)), Some(toggle)) = (&state, q.toggle) {
            self.switch_toggle(handle, q.id, s, toggle, def.clone());
        } else if let Some((s, def)) = state {
            let physical = def.periodic.is_some_and(|p| p.pulse == rz_rappelz::states::Pulse::PhysicalDamage);
            let power = self.power_of(handle, !physical);
            for target in posed {
                self.apply_state(target, handle, &s, def.clone(), power);
            }
        }
        for (target, packet) in vitals {
            for viewer in self.players.keys().copied().collect::<Vec<_>>() {
                if viewer != handle && !self.can_see(viewer, handle, level_now) && self.can_see(viewer, target, level_now) {
                    self.send_to(viewer, packet.clone());
                }
            }
        }
        if let (false, Some(list)) = (creature, list) {
            self.send_to(owner, list);
        }
        // Monstre tué par une créature : récompense au maître, comme ses coups [D].
        for m in killed {
            self.kill_monster(m, owner, level_now);
        }
    }
}

impl Session {
    /// Effet simple : état à poser, ou dégâts / soins seuls.
    pub(crate) fn effect_action(&self, q: &SpellQuote) -> Result<Action, Refusal> {
        Ok(match q.state {
            Some(s) => Action::State(self.ctx.data.states.get(s.id).ok_or("État non pris en charge.")?.clone()),
            None => Action::Effect,
        })
    }

    /// Refus d'une demande de créature : CASTING en erreur avec la créature pour lanceur, seul refus
    /// que sa machine d'état traite (TS_SC_RESULT ne va qu'au personnage, §19). Code à texte client
    /// (PM, recharge) quand il existe, sinon code muet et message du serveur.
    pub(crate) fn refuse_creature_cast(&self, req: &game::CsSkill, refusal: Refusal) {
        let Some(handle) = self.in_game.as_ref().map(|g| g.handle) else { return };
        let (code, text) = match refusal {
            Refusal::Code(code) => (code, None),
            Refusal::Text(why) => casting_code(why).map_or((casting_error::SILENT, Some(why)), |code| (code, None)),
        };
        let w = self.ctx.world.lock().unwrap();
        w.cast_refused(handle, req, code);
        if let Some(text) = text {
            w.notify(handle, text);
        }
    }

    /// Compétence prise en charge par ce module : niveau appris, recharge et clé.
    pub(crate) fn known_spells(&self) -> Vec<Known> {
        let Some(levels) = self.in_game.as_ref().and_then(|g| crate::skills::learned(&g.character).ok()) else {
            return Vec::new();
        };
        levels
            .into_iter()
            .filter_map(|(id, level)| self.ctx.data.spells.quote(id, level).map(|q| (id, level, q.cooldown, q.group)))
            .collect()
    }

    /// TS_CS_SKILL d'une compétence de ce module. Répond par TS_SC_RESULT, plus un message si refusé.
    pub fn cast_spell(&mut self, req: &game::CsSkill, q: SpellQuote) {
        let outcome = self.try_cast_spell(req, q);
        let Some(handle) = self.in_game.as_ref().map(|g| g.handle) else { return };
        if req.caster != handle {
            if let Err(refusal) = outcome {
                self.refuse_creature_cast(req, refusal);
            }
            return;
        }
        match outcome {
            Ok(()) => self.send(&msg::ScResult { request: gid::TS_CS_SKILL, result: msg::result::SUCCESS, value: 0 }),
            Err(Refusal::Text(why)) => {
                self.send(&msg::ScResult { request: gid::TS_CS_SKILL, result: msg::result::ACCESS_DENIED, value: 0 });
                self.ctx.world.lock().unwrap().notify(handle, why);
            }
            // Le client affiche le texte du code reçu par CASTING, puis RESULT libère l'action.
            Err(Refusal::Code(code)) => {
                self.ctx.world.lock().unwrap().cast_refused(handle, req, code);
                self.send(&msg::ScResult { request: gid::TS_CS_SKILL, result: code, value: 0 });
            }
        }
    }

    fn try_cast_spell(&self, req: &game::CsSkill, q: SpellQuote) -> Result<(), Refusal> {
        let g = self.in_game.as_ref().ok_or("Hors du monde.")?;
        if req.caster != g.handle {
            return self.try_cast_creature_spell(req, q);
        }
        let known = crate::skills::learned(&g.character).ok().and_then(|s| s.get(&q.id).copied()).unwrap_or(0);
        if req.skill_level == 0 || req.skill_level > known {
            return Err("Compétence non apprise.".into());
        }
        if req.caster != g.handle || ![req.x, req.y, req.z].iter().all(|v| v.is_finite()) {
            return Err("Demande invalide.".into());
        }
        if !matches!(q.kind, SpellKind::Summon | SpellKind::Unsummon) {
            let held = crate::stats::profile(&self.ctx.data, &g.character, &g.items).held;
            if !self.ctx.data.spells.weapon_fits(q.id, held) {
                return Err("Arme requise non équipée.".into());
            }
        }
        let action = match q.kind {
            SpellKind::Summon | SpellKind::Unsummon => {
                let pet = self.pet_of(req.target).ok_or("Aucune carte de créature sélectionnée.")?;
                if !g.items.iter().any(|i| i.guid == pet.card && i.in_bag()) {
                    return Err("La carte doit être dans le sac.".into());
                }
                if q.kind == SpellKind::Summon {
                    let creature = self.ctx.data.creatures.get(pet.entry);
                    let run_speed = creature.map_or(80.0, |c| c.run_speed.clamp(1, 250) as f32);
                    let attack_range = creature.map_or(24.0, |c| (c.attack_range as f32 * crate::spells::RANGE_UNIT_PER_POINT).clamp(20.0, 80.0));
                    Action::Summon { pet: pet.clone(), run_speed, attack_range }
                } else {
                    Action::Unsummon { card: pet.card }
                }
            }
            SpellKind::Taming => {
                let data = &self.ctx.data;
                let blank: Vec<(u32, u32)> =
                    g.items.iter().filter(|i| i.in_bag() && !g.pets.iter().any(|p| p.card == i.guid)).map(|i| (i.guid, i.entry)).collect();
                let (card, creature) = self
                    .ctx
                    .world
                    .lock()
                    .unwrap()
                    .taming_check(g.handle, req.target, &blank, |id| data.creatures.get(id).map(|c| c.card_id))
                    .map_err(Refusal::Code)?;
                let creature_name = data.creatures.get(creature).map(|c| data.strings.get(c.name_id).to_string()).unwrap_or_default();
                Action::Taming(crate::taming::Request { card, creature, creature_name, bonus: q.ratio as f32 })
            }
            // Arbres de créatures seulement (tf_summon) : le sac visé est celui du maître.
            SpellKind::CreateItem => return Err("Compétence réservée aux créatures.".into()),
            _ => self.effect_action(&q)?,
        };
        let known = self.known_spells();
        Ok(self.ctx.world.lock().unwrap().begin_spell(g.handle, g.character.guid, req.target, q, action, known)?)
    }
}
