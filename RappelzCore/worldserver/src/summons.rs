//! Invocations (docs/re/summon_protocol.md) : une carte de créature (objet du groupe 13) porte
//! une créature persistée dans `character_pet`. Le client invoque et renvoie par TS_CS_SKILL
//! 4001 / 4002, la cible étant le handle de la **carte**.
//!
//! Socle actuel : fiches (301), formation (303/324), invoquer, renvoyer, suivi du maître,
//! visibilité, combat, EXP. L'incantation de 4001 / 4002 est dans `spells.rs`, le renommage dans
//! `rename.rs`, l'évolution dans `evolution.rs`, la monture dans `mount.rs`, l'apprentissage dans
//! `creature_skills.rs` et le lancement de ses compétences dans `spells.rs`. Pas encore : équipement.
//!
//! Le client pilote lui-même sa créature (docs/re/summon_protocol.md §13) : attaque, déplacement
//! et annulation arrivent avec le handle de la créature. Le serveur ne la déplace que tant que le
//! client ne l'a jamais fait (client sans IA de créature, comme `rz-bot`).

use anyhow::Result;
use rz_database::pets::{self, Pet, NOT_IN_FORMATION};
use rz_proto::msg::{self, CreatureInfo, EnterKind, Message, MovePoint, ScEnter};
use rz_proto::msg_game::{self as game, id as gid, AttackInfo, FORMATION_SLOTS};
use rz_proto::RawPacket;

use crate::gameplay::{attack_for, defence_for, max_hp_for, max_mp_for, ITEM_HANDLE_BASE};
use crate::session::Session;
use crate::world::{Motion, World};
use rz_rappelz::states::Stat;

/// Plage de handles des créatures (monstres 0x2000…, PNJ 0x4000…, sol 0x5000…, sac 0x6000…).
pub const SUMMON_HANDLE_BASE: u32 = 0x3000_0000;
/// Créatures invoquées simultanément par joueur [D] (le client a deux emplacements).
pub const MAX_SUMMONED: usize = 1;
/// Distance au-delà de laquelle la créature rejoint son maître, et distance d'arrêt [D].
const FOLLOW_START: f32 = 40.0;
const FOLLOW_STOP: f32 = 20.0;
/// Au-delà (téléportation), la créature réapparaît près du maître [D].
const FOLLOW_SNAP: f32 = 300.0;
/// Délai entre deux coups (centièmes), comme le joueur [D].
const SUMMON_ATTACK_DELAY: u32 = 150;
/// Marge de portée, comme le joueur [D].
const ATTACK_SLACK: f32 = 45.0;
/// Corps d'une créature morte avant son renvoi : le client n'en renvoie aucune lui-même [D].
const DEATH_DELAY: u32 = 500;
/// Écart toléré entre le départ annoncé d'un déplacement et la position serveur.
const MOVE_TOLERANCE: f32 = 60.0;

pub fn summon_handle(card: u32) -> u32 {
    SUMMON_HANDLE_BASE + card
}

/// Niveau utilisable par les formules provisoires (u8) de `gameplay`.
fn capped(level: u16) -> u8 {
    level.min(u16::from(u8::MAX)) as u8
}

#[derive(Clone, Debug)]
pub struct SummonEntity {
    pub handle: u32,
    pub master: u32,
    pub code: u32,
    pub name: String,
    pub level: u16,
    pub hp: i32,
    pub max_hp: i32,
    pub mp: i32,
    pub max_mp: i32,
    pub layer: u8,
    pub motion: Motion,
    pub run_speed: f32,
    next_follow: u32,
    /// Unités du monde (db_creature `attack_range` × 12 [D]).
    pub attack_range: f32,
    pub attack_target: Option<u32>,
    next_attack: u32,
    /// Le client a déjà envoyé un déplacement pour elle : le serveur ne la conduit plus.
    client_driven: bool,
    dead_since: Option<u32>,
    /// PV/PM à renvoyer : un 1003 peut fausser la jauge de PV environ 2 s plus tard (§14) [D].
    vitals_again: Option<u32>,
    /// Montée par son maître (`mount.rs`).
    pub ridden: Option<crate::mount::Ridden>,
    /// Dernier coup donné, reçu ou compétence lancée (centièmes) : régénération ensuite, comme le joueur.
    pub last_combat: u32,
}

impl World {
    pub(crate) fn summon_enter(&self, handle: u32, now: u32) -> Option<Vec<RawPacket>> {
        let s = self.summons.get(&handle)?;
        let (x, y) = s.motion.position(now);
        let creature = CreatureInfo {
            hp: s.hp,
            max_hp: s.max_hp,
            mp: s.mp,
            max_mp: s.max_mp,
            level: i32::from(s.level),
            ..Default::default()
        };
        let kind = EnterKind::Summon { creature, master: s.master, code: s.code, name: s.name.clone(), flag: 0 };
        let mut out =
            vec![ScEnter { enter_type: msg::enter_type::CREATURE, handle, x, y, z: 0.0, layer: s.layer, kind }.to_packet()];
        if let Some(movement) = Self::move_packet(handle, s.layer, &s.motion, now) {
            out.push(movement);
        }
        // Bénédictions en cours, comme pour un joueur ou un monstre.
        out.extend(self.state_packets(handle));
        Some(out)
    }

    pub fn summoned_by(&self, master: u32) -> Vec<u32> {
        self.summons.values().filter(|s| s.master == master).map(|s| s.handle).collect()
    }

    /// Fait apparaître la créature de `master` ; faux si elle y est déjà ou si la limite est atteinte.
    pub fn summon(&mut self, master: u32, pet: &Pet, run_speed: f32, attack_range: f32) -> bool {
        let handle = summon_handle(pet.card);
        let now = self.now();
        if self.summons.contains_key(&handle) || self.summoned_by(master).len() >= MAX_SUMMONED {
            return false;
        }
        let Some(p) = self.players.get(&master).filter(|p| p.hp > 0) else { return false };
        let (x, y) = p.motion.position(now);
        let level = capped(pet.level);
        self.summons.insert(
            handle,
            SummonEntity {
                handle,
                master,
                code: pet.entry,
                name: pet.name.clone(),
                level: pet.level,
                hp: max_hp_for(level),
                max_hp: max_hp_for(level),
                mp: max_mp_for(level),
                max_mp: max_mp_for(level),
                layer: p.layer,
                motion: Motion::at(x + FOLLOW_STOP, y),
                run_speed,
                next_follow: 0,
                attack_range,
                attack_target: None,
                next_attack: 0,
                client_driven: false,
                dead_since: None,
                vitals_again: None,
                ridden: None,
                last_combat: 0,
            },
        );
        self.update_visibility();
        true
    }

    /// Fait disparaître une créature : 305 puis LEAVE pour tous ceux qui la voyaient.
    pub fn unsummon(&mut self, handle: u32) -> bool {
        // Le cavalier descend avant que la créature ne disparaisse (321 puis 305).
        self.unmount(handle);
        if !self.summons.contains_key(&handle) {
            return false;
        }
        // Ses états ne passent pas à la prochaine invocation (même handle, celui de la carte).
        self.clear_states(handle);
        self.summons.remove(&handle);
        let effect = game::Handle::<{ gid::TS_SC_UNSUMMON }>(handle).to_packet();
        self.hide(handle, Some(effect));
        true
    }

    fn hide(&mut self, handle: u32, before: Option<RawPacket>) {
        let leave = msg::ScLeave { handle }.to_packet();
        for p in self.players.values_mut() {
            if p.visible.remove(&handle) {
                if let Some(b) = &before {
                    let _ = p.tx.send(b.clone());
                }
                let _ = p.tx.send(leave.clone());
            }
        }
    }

    /// Créature de `master`, vivante.
    fn own_summon(&self, master: u32, handle: u32) -> bool {
        self.summons.get(&handle).is_some_and(|s| s.master == master && s.hp > 0)
    }

    /// Nouveau niveau : fiche (1002) et, si elle est invoquée, PV/PM pleins au nouveau maximum.
    pub(crate) fn summon_level_up(&mut self, master: u32, handle: u32, level: u16) {
        self.send_to(master, game::ScLevelUpdate { handle, level: i32::from(level), job_level: 0 }.to_packet());
        let Some(s) = self.summons.get_mut(&handle).filter(|s| s.hp > 0) else {
            let (hp, mp) = (max_hp_for(capped(level)), max_mp_for(capped(level)));
            self.send_to(master, game::ScHpMp { handle, hp, max_hp: hp, mp, max_mp: mp, ..Default::default() }.to_packet());
            return;
        };
        s.level = level;
        (s.max_hp, s.max_mp) = (max_hp_for(capped(level)), max_mp_for(capped(level)));
        (s.hp, s.mp) = (s.max_hp, s.max_mp);
        let vitals = Self::hpmp_packet(handle, s.hp, s.max_hp, s.mp, s.max_mp, 0);
        let level_packet = game::ScLevelUpdate { handle, level: i32::from(level), job_level: 0 }.to_packet();
        self.broadcast_around(handle, &level_packet, false);
        self.broadcast_around(handle, &vitals, false);
        self.to_master(master, handle, level_packet);
        self.to_master(master, handle, vitals);
    }

    /// Paquet de fiche pour un maître qui ne voit pas (ou plus) sa créature.
    pub(crate) fn to_master(&self, master: u32, handle: u32, packet: RawPacket) {
        if self.players.get(&master).is_some_and(|p| !p.visible.contains(&handle)) {
            self.send_to(master, packet);
        }
    }

    /// TS_CS_ATTACK_REQUEST avec le handle d'une créature.
    pub(crate) fn summon_attack(&mut self, master: u32, handle: u32, target: u32) -> bool {
        let now = self.now();
        let ok = self.own_summon(master, handle)
            && self.monsters.get(&target).is_some_and(|m| m.alive())
            && self.can_see(master, target, now)
            && self.summons[&handle].layer == 0
            && self.summons[&handle].ridden.is_none();
        if let Some(s) = self.summons.get_mut(&handle) {
            s.attack_target = ok.then_some(target);
        }
        if !ok {
            self.send_to(master, game::ScCantAttack { attacker: handle, target, reason: 1 }.to_packet());
        }
        ok
    }

    pub(crate) fn summon_stop(&mut self, master: u32, handle: u32) {
        if let Some(s) = self.summons.get_mut(&handle).filter(|s| s.master == master) {
            s.attack_target = None;
        }
    }

    /// TS_CS_MOVE_REQUEST avec le handle d'une créature.
    pub(crate) fn summon_move(&mut self, master: u32, req: msg::CsMoveRequest) {
        let now = self.now();
        let ridden = self.summons.get(&req.handle).is_some_and(|s| s.ridden.is_some());
        if !self.own_summon(master, req.handle) || ridden || req.points.len() > 64 || self.control(req.handle).no_move {
            return;
        }
        let s = self.summons.get_mut(&req.handle).unwrap();
        let (sx, sy) = s.motion.position(now);
        let start = if (sx - req.x).powi(2) + (sy - req.y).powi(2) <= MOVE_TOLERANCE.powi(2) { (req.x, req.y) } else { (sx, sy) };
        s.client_driven = true;
        s.motion = Motion { x: start.0, y: start.1, start_time: now, points: req.points.clone(), speed: s.run_speed };
        let (layer, speed) = (s.layer, s.run_speed.clamp(1.0, 255.0) as u8);
        let packet = msg::ScMove { start_time: now, handle: req.handle, tlayer: layer, speed, points: req.points }.to_packet();
        self.broadcast_around(req.handle, &packet, false);
    }

    /// Coups des créatures : même règle provisoire que le joueur (attaque selon le niveau).
    fn tick_summon_attacks(&mut self, now: u32) {
        let attackers: Vec<u32> = self.summons.values().filter(|s| s.hp > 0 && s.attack_target.is_some() && now >= s.next_attack).map(|s| s.handle).collect();
        for h in attackers {
            let s = &self.summons[&h];
            let (mh, master, level) = (s.attack_target.unwrap(), s.master, capped(s.level));
            let spos = s.motion.position(now);
            let Some(m) = self.monsters.get(&mh).filter(|m| m.alive()) else {
                self.summons.get_mut(&h).unwrap().attack_target = None;
                continue;
            };
            let mpos = m.motion.position(now);
            let d = ((spos.0 - mpos.0).powi(2) + (spos.1 - mpos.1).powi(2)).sqrt();
            if self.control(h).no_action {
                continue;
            }
            if d > s.attack_range + ATTACK_SLACK {
                if !s.client_driven && now >= s.next_follow && !self.control(h).no_move {
                    let t = ((d - s.attack_range * 0.8) / d).clamp(0.0, 1.0);
                    let dest = MovePoint { x: spos.0 + (mpos.0 - spos.0) * t, y: spos.1 + (mpos.1 - spos.1) * t };
                    let s = self.summons.get_mut(&h).unwrap();
                    s.next_follow = now + 50;
                    s.motion = Motion { x: spos.0, y: spos.1, start_time: now, points: vec![dest], speed: s.run_speed };
                    if let Some(packet) = Self::move_packet(h, s.layer, &self.summons[&h].motion, now) {
                        self.broadcast_around(h, &packet, false);
                    }
                }
                continue;
            }
            let attack = self.stat(h, Stat::Attack, attack_for(level));
            let delay = self.attack_delay(h, SUMMON_ATTACK_DELAY);
            let defence = self.mods(mh).apply(Stat::Defence, self.monsters[&mh].info.defence);
            let damage = crate::world::roll_damage(attack, defence);
            let (s_hp, s_mp) = {
                let s = self.summons.get_mut(&h).unwrap();
                s.next_attack = now + delay;
                s.last_combat = now;
                (s.hp, s.mp)
            };
            let m = self.monsters.get_mut(&mh).unwrap();
            m.hp = (m.hp - damage).max(0);
            m.target.get_or_insert(h);
            let (m_hp, m_max, m_mp) = (m.hp, m.info.hp, m.info.mp);
            let event = game::ScAttackEvent {
                attacker: h,
                target: mh,
                attack_speed: 100,
                attack_delay: (delay * 10).min(u32::from(u16::MAX)) as u16,
                attack_action: game::attack_action::ATTACK,
                attack_flag: 0,
                attacks: vec![AttackInfo {
                    damage,
                    target_hp: i64::from(m_hp),
                    target_mp: m_mp,
                    attacker_hp: i64::from(s_hp),
                    attacker_mp: s_mp,
                    ..Default::default()
                }],
            }
            .to_packet();
            self.broadcast_around(h, &event, true);
            self.broadcast_around(mh, &Self::hpmp_packet(mh, m_hp, m_max, m_mp, m_mp, -damage), false);
            self.wake(mh);
            if m_hp == 0 {
                // La récompense va au maître [D].
                self.kill_monster(mh, master, now);
            }
        }
    }

    /// Régénération des créatures invoquées hors combat : même règle provisoire que le joueur
    /// (5 % des PV et PM, 5 s après le dernier combat) [D].
    pub(crate) fn regen_summons(&mut self, now: u32) {
        let mut packets = Vec::new();
        for s in self.summons.values_mut() {
            if s.hp <= 0 || now.saturating_sub(s.last_combat) < 500 || (s.hp >= s.max_hp && s.mp >= s.max_mp) {
                continue;
            }
            s.hp = (s.hp + (s.max_hp / 20).max(1)).min(s.max_hp);
            s.mp = (s.mp + (s.max_mp / 20).max(1)).min(s.max_mp);
            packets.push((s.handle, s.master, Self::hpmp_packet(s.handle, s.hp, s.max_hp, s.mp, s.max_mp, 0)));
        }
        for (h, master, packet) in packets {
            self.broadcast_around(h, &packet, false);
            self.to_master(master, h, packet);
        }
    }

    /// Coup d'un monstre sur une créature.
    pub(crate) fn hit_summon(&mut self, mh: u32, h: u32, attack: i32, delay: u32, now: u32) {
        let Some(s) = self.summons.get(&h) else { return };
        let defence = self.stat(h, Stat::Defence, defence_for(capped(s.level)));
        let damage = crate::world::roll_damage(attack, defence);
        let (m_hp, m_mp) = self.monsters.get(&mh).map_or((0, 0), |m| (m.hp, m.info.mp));
        let s = self.summons.get_mut(&h).unwrap();
        s.hp = (s.hp - damage).max(0);
        s.last_combat = now;
        let (hp, max_hp, mp, max_mp, master) = (s.hp, s.max_hp, s.mp, s.max_mp, s.master);
        let event = game::ScAttackEvent {
            attacker: mh,
            target: h,
            attack_speed: 100,
            attack_delay: (delay * 10).min(u32::from(u16::MAX)) as u16,
            attack_action: game::attack_action::ATTACK,
            attack_flag: 0,
            attacks: vec![AttackInfo { damage, target_hp: i64::from(hp), target_mp: mp, attacker_hp: i64::from(m_hp), attacker_mp: m_mp, ..Default::default() }],
        }
        .to_packet();
        self.broadcast_around(h, &event, true);
        // 509 met aussi à jour la fiche du maître, qui la voit toujours.
        let vitals = Self::hpmp_packet(h, hp, max_hp, mp, max_mp, -damage);
        self.broadcast_around(h, &vitals, false);
        self.to_master(master, h, vitals);
        self.wake(h);
        if hp == 0 {
            self.summon_dies(h, now);
        }
    }

    fn summon_dies(&mut self, h: u32, now: u32) {
        self.mount_died(h);
        self.clear_states(h);
        if let Some(s) = self.summons.get_mut(&h) {
            (s.dead_since, s.attack_target) = (Some(now), None);
            s.motion.settle(now);
        }
        for m in self.monsters.values_mut().filter(|m| m.target == Some(h)) {
            m.target = None;
        }
    }

    /// Les créatures suivent leur maître (et le rejoignent après une téléportation).
    pub(crate) fn tick_summons(&mut self, now: u32) {
        self.tick_summon_attacks(now);
        let handles: Vec<u32> = self.summons.keys().copied().collect();
        for h in handles {
            let s = &self.summons[&h];
            let Some(p) = self.players.get(&s.master) else {
                self.unsummon(h);
                continue;
            };
            if s.vitals_again.is_some_and(|at| now >= at) {
                let (master, packet) = (s.master, Self::hpmp_packet(h, s.hp, s.max_hp, s.mp, s.max_mp, 0));
                self.summons.get_mut(&h).unwrap().vitals_again = None;
                self.send_to(master, packet);
            }
            let s = &self.summons[&h];
            // Montée : elle reste sous son cavalier, sans paquet de déplacement (le client les lie).
            if s.ridden.is_some() {
                let (motion, layer) = (p.motion.clone(), p.layer);
                let s = self.summons.get_mut(&h).unwrap();
                (s.motion, s.layer) = (motion, layer);
                continue;
            }
            if let Some(t) = s.dead_since {
                if now.saturating_sub(t) >= DEATH_DELAY {
                    self.unsummon(h);
                }
                continue;
            }
            // Le client conduit sa créature, elle combat ou incante : pas de suivi serveur.
            if s.client_driven || s.attack_target.is_some() || self.spells.contains_key(&h) {
                continue;
            }
            let (mx, my) = p.motion.position(now);
            let (sx, sy) = s.motion.position(now);
            let d = ((mx - sx).powi(2) + (my - sy).powi(2)).sqrt();
            let (layer, master_speed) = (p.layer, f32::from(p.move_speed));
            if s.layer != layer || d > FOLLOW_SNAP {
                // Disparaît à l'ancienne position ; `update_visibility` la montre à la nouvelle.
                self.hide(h, None);
                let s = self.summons.get_mut(&h).unwrap();
                s.layer = layer;
                s.motion = Motion::at(mx + FOLLOW_STOP, my);
                continue;
            }
            if d > FOLLOW_START && now >= s.next_follow {
                let t = (d - FOLLOW_STOP) / d;
                let dest = MovePoint { x: sx + (mx - sx) * t, y: sy + (my - sy) * t };
                let s = self.summons.get_mut(&h).unwrap();
                s.next_follow = now + 50;
                s.motion = Motion { x: sx, y: sy, start_time: now, points: vec![dest], speed: s.run_speed.max(master_speed) };
                if let Some(packet) = Self::move_packet(h, layer, &self.summons[&h].motion, now) {
                    self.broadcast_around(h, &packet, false);
                }
            }
        }
    }
}

impl Session {
    /// Créature liée à un objet carte du personnage.
    pub fn pet_of(&self, item_handle: u32) -> Option<&Pet> {
        self.in_game.as_ref()?.pets.iter().find(|p| ITEM_HANDLE_BASE + p.card == item_handle)
    }

    /// La créature de cette carte est-elle invoquée, ou en cours d'invocation ?
    pub fn is_summoned(&self, item_handle: u32) -> bool {
        self.pet_of(item_handle).is_some_and(|p| {
            let w = self.ctx.world.lock().unwrap();
            w.summons.contains_key(&summon_handle(p.card)) || w.summoning(p.card).is_some()
        })
    }

    /// Accorde les fiches de créature avec les cartes possédées : nouvelles cartes (créature reprise
    /// avec sa carte après un échange ; carte vierge, ou créature créée au niveau 1 si
    /// `Rappelz.BlankCreatureCards` = 0) et cartes disparues (302).
    pub async fn sync_pets(&mut self) -> Result<()> {
        let ctx = self.ctx.clone();
        let Some(g) = &self.in_game else { return Ok(()) };
        let owner = g.character.guid;
        let cards: Vec<(u32, u32)> = g
            .items
            .iter()
            .filter_map(|i| ctx.data.items.get(&i.entry).map(|d| (i.guid, d.card_creature)).filter(|(_, c)| *c != 0))
            .collect();
        let gone: Vec<u32> = g.pets.iter().map(|p| p.card).filter(|c| !cards.iter().any(|(guid, _)| guid == c)).collect();
        // Carte vierge réservée par un apprivoisement et sortie du sac (vendue, échangée, jetée).
        let in_bag = |card: u32| g.items.iter().any(|i| i.guid == card && i.in_bag());
        let reserved: Vec<u32> = {
            let w = ctx.world.lock().unwrap();
            w.tamings.values().filter(|t| t.guid == owner && !in_bag(t.card)).map(|t| t.card).collect()
        };
        for card in reserved {
            ctx.world.lock().unwrap().taming_card_gone(card);
        }
        let missing: Vec<(u32, u32)> = cards.into_iter().filter(|(c, _)| !g.pets.iter().any(|p| p.card == *c)).collect();

        for card in gone {
            {
                let mut w = self.ctx.world.lock().unwrap();
                if let Some(caster) = w.summoning(card) {
                    w.cancel_spell(caster);
                }
                w.unsummon(summon_handle(card));
            }
            self.ctx.world.lock().unwrap().taming_card_gone(card);
            self.in_game.as_mut().unwrap().pets.retain(|p| p.card != card);
            self.in_game.as_mut().unwrap().creature_progress.remove(&card);
            self.send(&game::Handle::<{ gid::TS_SC_REMOVE_SUMMON_INFO }>(ITEM_HANDLE_BASE + card));
        }
        for (card, entry) in missing {
            let pet = match pets::by_card(&ctx.chars, card).await? {
                Some((row_owner, mut pet)) => {
                    if row_owner != owner {
                        pets::transfer(&ctx.chars, card, owner).await?;
                        pet.slot = NOT_IN_FORMATION;
                    }
                    pet
                }
                // Carte vierge : elle se remplit par l'apprivoisement (taming.rs).
                None if ctx.settings.blank_cards => continue,
                None => {
                    let name = ctx.data.creatures.get(entry).map(|c| ctx.data.strings.get(c.name_id)).unwrap_or_default();
                    // Nom du paquet : 18 caractères utiles (char[19]).
                    let pet = Pet { card, entry, level: 1, exp: 0, name: name.chars().take(18).collect(), slot: NOT_IN_FORMATION };
                    pets::insert(&ctx.chars, owner, &pet).await?;
                    pet
                }
            };
            self.load_creature_progress(card).await?;
            self.send_pet(&pet);
            self.send_creature_skills(card, None);
            self.in_game.as_mut().unwrap().pets.push(pet);
            // L'inventaire de connexion part avant les fiches : la carte reprend son `summon_code` et
            // ses niveaux de stade (socket[1..3], relus seulement si la fiche 301 existe).
            if let Some(item) = self.in_game.as_ref().unwrap().items.iter().find(|i| i.guid == card).cloned() {
                let info = self.item_info(&item);
                self.send(&game::ScInventory { items: vec![info] });
            }
        }
        Ok(())
    }

    /// Apprivoisement réussi : la carte vierge reçoit la créature au niveau 1 (fiche 301, puis la
    /// carte avec son `summon_code`).
    pub(crate) async fn tame_card(&mut self, card: u32, entry: u32, name: String) -> Result<()> {
        let ctx = self.ctx.clone();
        let Some(g) = &self.in_game else { return Ok(()) };
        let owner = g.character.guid;
        let Some(item) = g.items.iter().find(|i| i.guid == card && i.in_bag()).cloned() else {
            tracing::warn!("apprivoisement : carte {card} absente du sac de {owner}");
            return Ok(());
        };
        if g.pets.iter().any(|p| p.card == card) || pets::by_card(&ctx.chars, card).await?.is_some() {
            tracing::warn!("apprivoisement : carte {card} déjà remplie");
            return Ok(());
        }
        // Nom du paquet : 18 caractères utiles (char[19]).
        let pet = Pet { card, entry, level: 1, exp: 0, name: name.chars().take(18).collect(), slot: NOT_IN_FORMATION };
        pets::insert(&ctx.chars, owner, &pet).await?;
        self.in_game.as_mut().unwrap().creature_progress.insert(card, Default::default());
        self.send_pet(&pet);
        self.in_game.as_mut().unwrap().pets.push(pet);
        let info = self.item_info(&item);
        self.send(&game::ScInventory { items: vec![info] });
        Ok(())
    }

    /// EXP et JP de la créature invoquée, sauvegardés avant d'être annoncés (comme ceux du joueur). Les
    /// JP suivent le même taux que l'EXP et continuent au niveau maximal [D].
    pub(crate) async fn summon_reward(&mut self, card: u32, monster_exp: i64, monster_jp: i64) -> Result<()> {
        let ctx = self.ctx.clone();
        let Some(book) = &ctx.data.progression else { return Ok(()) };
        let Some(g) = &self.in_game else { return Ok(()) };
        let Some(pet) = g.pets.iter().find(|p| p.card == card).cloned() else { return Ok(()) };
        let max = ctx.data.creatures.get(pet.entry).map_or(60, |c| c.max_level());
        let gain = (monster_exp as f64 * f64::from(ctx.settings.summon_exp_rate)).round() as i64;
        // Au niveau maximal de son stade, elle ne gagne plus rien (texte 1141).
        let cap = book.summon_exp_cap(max).min(i64::from(u32::MAX));
        let exp = (i64::from(pet.exp) + gain.max(0)).min(cap.max(i64::from(pet.exp)));
        let jp_gain = (monster_jp as f64 * f64::from(ctx.settings.summon_exp_rate)).round().max(0.0) as i64;
        if exp == i64::from(pet.exp) && jp_gain == 0 {
            return Ok(());
        }
        let level = book.summon_level(exp, max).max(pet.level);
        let mut progress = self.creature_progress(card);
        progress.set_jp(progress.jp().saturating_add(jp_gain));
        pets::save_progress(&ctx.chars, card, level, exp as u32, &progress).await?;
        let jp = progress.jp();
        let g = self.in_game.as_mut().unwrap();
        g.creature_progress.insert(card, progress);
        let p = g.pets.iter_mut().find(|p| p.card == card).unwrap();
        (p.exp, p.level) = (exp as u32, level);
        let handle = summon_handle(card);
        self.send(&game::ScExpUpdate { handle, exp, jp });
        if level != pet.level {
            // Niveau du stade courant : socket de la carte.
            self.resend_card(card);
        }
        let mut w = ctx.world.lock().unwrap();
        let resend = w.now() + 250;
        if let Some(s) = w.summons.get_mut(&handle) {
            s.vitals_again = Some(resend);
        }
        let master = self.in_game.as_ref().unwrap().handle;
        w.notify(master, &format!("{} : +{} EXP, +{jp_gain} JP.", pet.name, exp - i64::from(pet.exp)));
        if level != pet.level {
            w.summon_level_up(master, handle, level);
            w.notify(master, &format!("{} atteint le niveau {level} !", pet.name));
        }
        Ok(())
    }

    /// Fiche d'une créature : 301 puis niveau, EXP et PV/PM sur son handle.
    fn send_pet(&self, pet: &Pet) {
        let handle = summon_handle(pet.card);
        let level = capped(pet.level);
        self.send(&game::ScAddSummonInfo {
            card_handle: ITEM_HANDLE_BASE + pet.card,
            summon_handle: handle,
            name: pet.name.clone(),
            code: pet.entry as i32,
            level: i32::from(pet.level),
            sp: 0,
        });
        self.send(&game::ScLevelUpdate { handle, level: i32::from(pet.level), job_level: 0 });
        self.send(&game::ScExpUpdate { handle, exp: i64::from(pet.exp), jp: self.creature_progress(pet.card).jp() });
        let (hp, mp) = (max_hp_for(level), max_mp_for(level));
        self.send(&game::ScHpMp { handle, hp, max_hp: hp, mp, max_mp: mp, ..Default::default() });
    }

    /// TM_EQUIP_SUMMON : formation actuelle.
    pub fn send_formation(&self) {
        let Some(g) = &self.in_game else { return };
        let mut cards = [0; FORMATION_SLOTS];
        for p in g.pets.iter().filter(|p| usize::from(p.slot) < FORMATION_SLOTS) {
            cards[usize::from(p.slot)] = ITEM_HANDLE_BASE + p.card;
        }
        self.send(&game::EquipSummon { open_dialog: 0, cards });
    }

    /// TM_EQUIP_SUMMON reçu : nouvelle formation (cartes du sac uniquement, sans doublon).
    pub async fn set_formation(&mut self, req: game::EquipSummon) -> Result<()> {
        let ctx = self.ctx.clone();
        let Some(g) = &self.in_game else { return Ok(()) };
        let owner = g.character.guid;
        let in_bag = |card: u32| g.items.iter().any(|i| i.guid == card && i.in_bag());
        let wanted: Vec<(u32, u8)> = req
            .cards
            .iter()
            .enumerate()
            .filter(|(_, h)| **h != 0)
            .map(|(slot, h)| (h.wrapping_sub(ITEM_HANDLE_BASE), slot as u8))
            .collect();
        let valid = wanted.iter().all(|(card, _)| g.pets.iter().any(|p| p.card == *card) && in_bag(*card))
            && wanted.iter().all(|(card, _)| wanted.iter().filter(|(c, _)| c == card).count() == 1);
        if valid {
            let slot_of = |card: u32| wanted.iter().find(|(c, _)| *c == card).map_or(NOT_IN_FORMATION, |(_, s)| *s);
            let changes: Vec<(u32, u8)> =
                g.pets.iter().map(|p| (p.card, slot_of(p.card))).filter(|(c, s)| g.pets.iter().any(|p| p.card == *c && p.slot != *s)).collect();
            pets::save_formation(&ctx.chars, owner, &changes).await?;
            for (card, slot) in changes {
                if let Some(p) = self.in_game.as_mut().unwrap().pets.iter_mut().find(|p| p.card == card) {
                    p.slot = slot;
                }
            }
        }
        // Confirmation (ou rappel de la formation en vigueur si la demande est invalide).
        self.send_formation();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handle_ranges() {
        assert!(summon_handle(1) > SUMMON_HANDLE_BASE && summon_handle(0x0fff_ffff) < 0x4000_0000);
        assert_eq!(capped(300), 255);
    }
}
