//! État du monde partagé : joueurs connectés, PNJ, monstres, déplacements, visibilité et
//! combat. Équivalent simplifié du `World` + `Map` d'AzerothCore (une seule carte, visibilité
//! par distance recalculée à chaque tick).

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use rz_rappelz::states::Stat;
use rz_proto::msg::{self, CreatureInfo, EnterKind, MovePoint, PlayerEnterInfo, ScEnter};
use rz_proto::msg_game::{self as game, AttackInfo};
use rz_proto::{Message, RawPacket};
use tokio::sync::mpsc::UnboundedSender;

use crate::data::{GameData, MonsterInfo};

/// Plages de handles distinctes par type d'objet.
const NPC_HANDLE_BASE: u32 = 0x4000_0000;
const MONSTER_HANDLE_BASE: u32 = 0x2000_0000;

/// Durées en centièmes de seconde (horloge TS_TIMESYNC).
const PLAYER_ATTACK_DELAY: u32 = 150;
const MONSTER_ATTACK_DELAY: u32 = 200;
const MONSTER_CORPSE_TIME: u32 = 300;
const REGEN_INTERVAL: u32 = 300;

/// Trajet en cours : départ (position, horloge) puis points à suivre à vitesse constante.
#[derive(Clone, Debug)]
pub struct Motion {
    pub x: f32,
    pub y: f32,
    pub start_time: u32,
    pub points: Vec<MovePoint>,
    pub speed: f32,
}

impl Motion {
    pub fn at(x: f32, y: f32) -> Self {
        Self { x, y, start_time: 0, points: Vec::new(), speed: 0.0 }
    }

    /// Position à l'instant `now` (centièmes de seconde) ; `speed` en unités par seconde.
    pub fn position(&self, now: u32) -> (f32, f32) {
        if self.points.is_empty() || self.speed <= 0.0 {
            return (self.x, self.y);
        }
        let mut budget = self.speed * now.saturating_sub(self.start_time) as f32 / 100.0;
        let (mut x, mut y) = (self.x, self.y);
        for p in &self.points {
            let d = ((p.x - x).powi(2) + (p.y - y).powi(2)).sqrt();
            if d >= budget {
                let t = if d > 0.0 { budget / d } else { 0.0 };
                return (x + (p.x - x) * t, y + (p.y - y) * t);
            }
            budget -= d;
            x = p.x;
            y = p.y;
        }
        (x, y)
    }

    /// Fige la position courante comme nouveau départ.
    pub fn settle(&mut self, now: u32) {
        let (x, y) = self.position(now);
        *self = Self::at(x, y);
    }

    /// A snapshot already supplies the current position; do not replay reached waypoints.
    pub(crate) fn remaining_points(&self, now: u32) -> Vec<MovePoint> {
        if self.speed <= 0.0 { return Vec::new(); }
        let mut budget = self.speed * now.saturating_sub(self.start_time) as f32 / 100.0;
        let (mut x, mut y) = (self.x, self.y);
        for (index, point) in self.points.iter().enumerate() {
            let distance = dist((x, y), (point.x, point.y));
            if distance > budget { return self.points[index..].to_vec(); }
            budget -= distance;
            (x, y) = (point.x, point.y);
        }
        Vec::new()
    }
}

/// Événements du monde destinés à la session du joueur (qui possède le personnage en base).
#[derive(Debug)]
pub enum WorldEvent {
    /// Monstre tué : récompenses.
    /// `summon` : carte de la créature invoquée et vivante du tueur, qui gagne aussi de l'EXP.
    Reward { exp: i64, jp: i64, gold: i64, monster: String, monster_id: u32, summon: Option<u32> },
    /// Le joueur est mort : il le reste jusqu'à sa demande (513) ou au délai `AutoResurrectSeconds`.
    Died,
    /// Délai écoulé sans demande : retour au point de retour.
    AutoResurrect,
    /// Échange exécuté : objets perdus (guid, restant), objets reçus, variation de rupees.
    /// Échange à l'issue SQL incertaine : quitter sans sauvegarder.
    TradeUncertain,
    TradeApplied { lost: Vec<(u32, u32)>, gained: Vec<rz_database::trade::Received>, gold_delta: i64 },
    /// Apprivoisement réussi : la carte (guid d'objet) reçoit la créature.
    Tamed { card: u32, creature: u32, name: String },
    /// FIRE d'une création (9001) de la créature du joueur : objets à créer dans son sac.
    Created { skill: u32, creation: rz_rappelz::spells::Creation },
}

pub struct PlayerEntity {
    pub handle: u32,
    pub guid: u32,
    pub account_id: u32,
    pub name: String,
    pub gm_level: u8,
    pub z: f32,
    pub layer: u8,
    pub motion: Motion,
    pub enter: PlayerEnterInfo,
    pub wear: [i32; game::WEAR_SLOTS],
    pub tx: UnboundedSender<RawPacket>,
    pub events: UnboundedSender<WorldEvent>,
    pub visible: HashSet<u32>,
    pub hp: i32,
    pub max_hp: i32,
    pub mp: i32,
    pub max_mp: i32,
    /// Part due au niveau, sans bonus.
    pub base_max_hp: i32,
    pub base_max_mp: i32,
    pub(crate) profile: crate::stats::Profile,
    pub attack: i32,
    pub defence: i32,
    /// Configured wire speed; resting Motion::at deliberately has speed zero.
    pub move_speed: u8,
    pub attack_target: Option<u32>,
    pub next_attack: u32,
    pub last_combat: u32,
    /// Heure de la mort (horloge `now`), tant que le joueur n'est pas ressuscité.
    pub dead_since: Option<u32>,
}

pub struct NpcEntity {
    pub handle: u32,
    pub npc_id: u32,
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub creature: CreatureInfo,
}

pub struct MonsterEntity {
    pub(crate) corpse_consumed:bool,
    pub(crate) corpse_generation:u64,
    pub handle: u32,
    pub info: MonsterInfo,
    pub home: (f32, f32),
    pub z: f32,
    pub motion: Motion,
    pub hp: i32,
    pub respawn_secs: u32,
    /// Horloge de la mort (cadavre puis réapparition).
    pub dead_since: Option<u32>,
    pub target: Option<u32>,
    pub next_attack: u32,
    pub next_chase: u32,
}

impl MonsterEntity {
    pub(crate) fn alive(&self) -> bool {
        self.dead_since.is_none()
    }

    fn creature_info(&self) -> CreatureInfo {
        CreatureInfo {
            hp: self.hp,
            max_hp: self.info.hp,
            mp: self.info.mp,
            max_mp: self.info.mp,
            level: self.info.level,
            race: self.info.race,
            ..Default::default()
        }
    }
}

pub struct World {
    pub(crate) casts:HashMap<u32,crate::casting::PendingCast>,
    /// Échanges entre joueurs en cours (TS_TRADE).
    pub(crate) trades: crate::trade::Trades,
    /// États en cours par porteur (`states.rs`).
    pub(crate) states: crate::states::States,
    /// Compétences en cours d'incantation (`spells.rs`).
    pub(crate) spells: HashMap<u32, crate::spells::PendingSpell>,
    /// Créatures invoquées.
    pub(crate) summons: HashMap<u32, crate::summons::SummonEntity>,
    /// Objets au sol (butin, objets jetés).
    pub(crate) ground: crate::ground::Ground,
    /// Tables de butin AzerothCore (creature/reference_loot_template).
    pub(crate) loot: crate::loot::LootStore,
    pub(crate) cast_cooldowns:HashMap<(u32,u32),u64>,
    /// Recharges des objets : (guid du personnage, groupe) → fin (horloge de cast_clock).
    pub(crate) item_cooldowns:HashMap<(u32,u32),u64>,
    pub(crate) parties: crate::party::Parties,
    pub(crate) guilds: crate::guild::Guilds,
    pub(crate) socials: crate::friend::Socials,
    /// Charmes d'apprivoisement en cours, par monstre (`taming.rs`).
    pub(crate) tamings: crate::taming::Tamings,
    pub(crate) party_clients: HashSet<u32>,
    pub(crate) party_sent: HashMap<u32,rz_proto::party::ScPartyState>,
    started: Instant,
    pub players: HashMap<u32, PlayerEntity>,
    pub npcs: HashMap<u32, NpcEntity>,
    pub monsters: HashMap<u32, MonsterEntity>,
    next_handle: u32,
    next_monster_handle: u32,
    pub visibility_distance: f32,
    pub max_online: usize,
    last_regen: u32,
}

fn dist((ax, ay): (f32, f32), (bx, by): (f32, f32)) -> f32 {
    ((ax - bx).powi(2) + (ay - by).powi(2)).sqrt()
}

/// Dégâts d'un coup : attaque − défense/2, ±10 %, au moins 1.
pub(crate) fn roll_damage(attack: i32, defence: i32) -> i32 {
    let base = (attack - defence / 2).max(1) as f32;
    (base * (0.9 + rand::random::<f32>() * 0.2)).round().max(1.0) as i32
}

impl World {
    pub fn new(data: &GameData, visibility_distance: f32) -> Self {
        let npcs = data
            .npcs
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let handle = NPC_HANDLE_BASE + i as u32;
                (
                    handle,
                    NpcEntity {
                        handle,
                        npc_id: n.npc_id,
                        name: n.name.clone(),
                        x: n.x,
                        y: n.y,
                        z: n.z,
                        creature: CreatureInfo {
                            face_direction: n.orientation,
                            hp: n.hp,
                            max_hp: n.hp,
                            mp: n.mp,
                            max_mp: n.mp,
                            level: n.level,
                            race: n.race,
                            ..Default::default()
                        },
                    },
                )
            })
            .collect();
        let mut world = Self {
            parties:Default::default(),guilds:Default::default(),socials:Default::default(),tamings:Default::default(),party_clients:HashSet::new(),party_sent:HashMap::new(),
            started: Instant::now(),
            players: HashMap::new(),
            npcs,
            monsters: HashMap::new(),
            next_handle: 1,
            next_monster_handle: MONSTER_HANDLE_BASE,
            visibility_distance,
            max_online: 0,
            last_regen: 0, trades: Default::default(), states: Default::default(), spells: Default::default(), summons: Default::default(), ground: Default::default(), loot: Default::default(), casts:HashMap::new(),cast_cooldowns:HashMap::new(),item_cooldowns:HashMap::new(),
        };
        for &(_, id, x, y, z, respawn) in &data.monster_spawns {
            if let Some(info) = data.monsters.get(&id) {
                world.spawn_monster(info.clone(), x, y, z, respawn);
            }
        }
        world
    }

    /// Horloge de jeu en centièmes de seconde (TS_TIMESYNC).
    pub fn now(&self) -> u32 {
        (self.started.elapsed().as_millis() / 10) as u32
    }
    pub(crate) fn cast_clock(&self)->u64 {(self.started.elapsed().as_millis()/10) as u64}

    pub fn uptime_secs(&self) -> u64 {
        self.started.elapsed().as_secs()
    }

    pub fn allocate_handle(&mut self) -> u32 {
        let h = self.next_handle;
        self.next_handle += 1;
        h
    }

    pub fn spawn_monster(&mut self, info: MonsterInfo, x: f32, y: f32, z: f32, respawn_secs: u32) -> u32 {
        let handle = self.next_monster_handle;
        self.next_monster_handle += 1;
        let hp = info.hp;
        self.monsters.insert(
            handle,
            MonsterEntity {
                handle,
                info,
                home: (x, y),
                z,
                motion: Motion::at(x, y),
                hp,
                respawn_secs: respawn_secs.max(5),
                dead_since: None,
                corpse_consumed:false,corpse_generation:0,
                target: None,
                next_attack: 0,
                next_chase: 0,
            },
        );
        handle
    }

    pub fn add_player(&mut self, player: PlayerEntity) {
        let handle = player.handle;
        self.players.insert(handle, player);
        self.max_online = self.max_online.max(self.players.len());
        self.party_login(handle);
        self.guild_login(handle);
        self.friend_login(handle);
    }

    /// Retire un joueur et prévient ceux qui le voyaient.
    pub fn remove_player(&mut self, handle: u32) -> Option<PlayerEntity> {
        self.cancel_restoration(handle);
        self.cancel_trade(handle);
        self.taming_logout(handle);
        for summon in self.summoned_by(handle) {
            self.unsummon(summon);
        }
        self.clear_states(handle);
        let p = self.players.remove(&handle)?;
        self.party_logout(p.guid, &p.name);
        self.guild_logout(p.guid, &p.name);
        self.friend_logout(p.guid, &p.name);
        self.party_clients.remove(&handle);self.party_sent.remove(&handle);
        self.publish_parties();
        let leave = msg::ScLeave { handle }.to_packet();
        for other in self.players.values_mut() {
            if other.visible.remove(&handle) {
                let _ = other.tx.send(leave.clone());
            }
        }
        for m in self.monsters.values_mut() {
            if m.target == Some(handle) {
                m.target = None;
            }
        }
        Some(p)
    }

    pub fn find_by_name(&self, name: &str) -> Option<&PlayerEntity> {
        self.players.values().find(|p| p.name.eq_ignore_ascii_case(name))
    }

    pub fn player_position(&self, handle: u32) -> Option<(f32, f32)> {
        let now = self.now();
        self.players.get(&handle).map(|p| p.motion.position(now))
    }

    fn player_enter(&self, p: &PlayerEntity, now: u32) -> RawPacket {
        let (x, y) = p.motion.position(now);
        let mut enter = p.enter.clone();
        // Combat/regen update the live entity; the appearance cache is not a vitals store.
        enter.creature.hp = p.hp;
        enter.creature.max_hp = p.max_hp;
        enter.creature.mp = p.mp;
        enter.creature.max_mp = p.max_mp;
        ScEnter { enter_type: 0, handle: p.handle, x, y, z: p.z, layer: p.layer, kind: EnterKind::Player(enter) }
            .to_packet()
    }

    fn wear_packet(p: &PlayerEntity) -> RawPacket {
        game::ScWearInfo { handle: p.handle, wear_info: p.wear, ..Default::default() }.to_packet()
    }

    /// Send the current owner combat snapshot, never an observer's private statistics.
    pub fn publish_stats(&self, owner:u32) {
        if let Some(snapshot) = self.stat_snapshot(owner) {
            self.send_to(owner, snapshot.to_packet());
        }
    }

    /// Paquets d'apparition d'un objet du monde (ENTER + données associées).
    fn enter_packets(&self, handle: u32, now: u32) -> Vec<RawPacket> {
        if let Some(p) = self.players.get(&handle) {
            let mut packets = vec![self.player_enter(p, now), Self::wear_packet(p)];
            if let Some(movement) = Self::move_packet(handle, p.layer, &p.motion, now) { packets.push(movement); }
            packets.extend(self.state_packets(handle));
            return packets;
        }
        if let Some(p) = self.ground_enter(handle) {
            return vec![p];
        }
        if let Some(packets) = self.summon_enter(handle, now) {
            return packets;
        }
        if let Some(n) = self.npcs.get(&handle) {
            let kind = EnterKind::Npc { creature: n.creature.clone(), npc_id: n.npc_id };
            return vec![ScEnter { enter_type: 0, handle, x: n.x, y: n.y, z: n.z, layer: 0, kind }.to_packet()];
        }
        if let Some(m) = self.monsters.get(&handle) {
            let (x, y) = m.motion.position(now);
            // Le client compare l'id à la valeur brute (bit-permutée) de db_monster.rdb.
            let monster_id = rz_rappelz::rdb::monster_id_encode(m.info.id);
            let kind = EnterKind::Monster { creature: m.creature_info(), is_tamed: false, monster_id };
            let mut out = vec![ScEnter { enter_type: 0, handle, x, y, z: m.z, layer: 0, kind }.to_packet()];
            if let Some(movement) = Self::move_packet(handle, 0, &m.motion, now) {
                out.push(movement);
            }
            out.extend(self.state_packets(handle));
            return out;
        }
        Vec::new()
    }

    /// Réponse à TS_CS_QUERY : renvoie l'ENTER d'un objet visible.
    pub fn query(&self, viewer: u32, handle: u32) {
        let now = self.now();
        if !self.can_see(viewer, handle, now) {
            return;
        }
        for p in self.enter_packets(handle, now) {
            self.send_to(viewer, p);
        }
        if viewer==handle {self.publish_stats(handle);}
    }

    /// Require an announced object and current visibility: the cached set can lag a tick.
    pub fn can_see(&self, viewer: u32, handle: u32, now: u32) -> bool {
        let Some(player) = self.players.get(&viewer) else { return false };
        if viewer == handle { return true; }
        if !player.visible.contains(&handle) { return false; }
        let position = if let Some(other) = self.players.get(&handle) {
            if other.layer != player.layer { return false; }
            other.motion.position(now)
        } else if let Some(summon) = self.summons.get(&handle) {
            if summon.layer != player.layer { return false; }
            summon.motion.position(now)
        } else if player.layer != 0 {
            return false;
        } else if let Some(npc) = self.npcs.get(&handle) {
            (npc.x, npc.y)
        } else if let Some(monster) = self.monsters.get(&handle) {
            if monster.corpse_consumed {return false;}
            if !monster.alive() && !monster.dead_since.is_some_and(|t| now.saturating_sub(t) < MONSTER_CORPSE_TIME) {
                return false;
            }
            monster.motion.position(now)
        } else {
            return false;
        };
        dist(player.motion.position(now), position) <= self.visibility_distance
    }

    pub fn visible_npc(&self, viewer: u32, handle: u32) -> Option<(u32,String)> {
        if !self.can_see(viewer,handle,self.now()) { return None; }
        self.npcs.get(&handle).map(|npc|(npc.npc_id,npc.name.clone()))
    }

    pub(crate) fn move_packet(handle: u32, layer: u8, motion: &Motion, now: u32) -> Option<RawPacket> {
        let points = motion.remaining_points(now);
        if points.is_empty() { return None; }
        Some(msg::ScMove { start_time: now, handle, tlayer: layer,
            speed: motion.speed.clamp(1.0, 255.0) as u8, points }.to_packet())
    }

    /// Recalcule ce que voit chaque joueur et envoie les TS_SC_ENTER / TS_SC_LEAVE.
    pub fn update_visibility(&mut self) {
        let now = self.now();
        let range2 = self.visibility_distance * self.visibility_distance;
        let positions: Vec<(u32, f32, f32, u8)> = self
            .players
            .values()
            .map(|p| {
                let (x, y) = p.motion.position(now);
                (p.handle, x, y, p.layer)
            })
            .collect();

        let mut outgoing: Vec<(u32, RawPacket)> = Vec::new();
        for &(handle, x, y, layer) in &positions {
            let mut now_visible = HashSet::new();
            for &(other, ox, oy, olayer) in &positions {
                if other != handle && olayer == layer && (ox - x).powi(2) + (oy - y).powi(2) <= range2 {
                    now_visible.insert(other);
                }
            }
            for s in self.summons.values() {
                let (sx, sy) = s.motion.position(now);
                if s.layer == layer && (sx - x).powi(2) + (sy - y).powi(2) <= range2 {
                    now_visible.insert(s.handle);
                }
            }
            for g in self.ground.items.values() {
                if g.layer == layer && (g.x - x).powi(2) + (g.y - y).powi(2) <= range2 {
                    now_visible.insert(g.handle);
                }
            }
            if layer == 0 {
                for n in self.npcs.values() {
                    if (n.x - x).powi(2) + (n.y - y).powi(2) <= range2 {
                        now_visible.insert(n.handle);
                    }
                }
                for m in self.monsters.values() {
                    let (mx, my) = m.motion.position(now);
                    let corpse = !m.corpse_consumed && m.dead_since.is_some_and(|t| now.saturating_sub(t) < MONSTER_CORPSE_TIME);
                    if (m.alive() || corpse) && (mx - x).powi(2) + (my - y).powi(2) <= range2 {
                        now_visible.insert(m.handle);
                    }
                }
            }
            let player = &self.players[&handle];
            let fresh: Vec<u32> = now_visible.difference(&player.visible).copied().collect();
            for &h in &fresh {
                for p in self.enter_packets(h, now) {
                    outgoing.push((handle, p));
                }
            }
            for p in self.mount_links(handle, &now_visible, &fresh, now) {
                outgoing.push((handle, p));
            }
            for &h in player.visible.difference(&now_visible) {
                outgoing.push((handle, msg::ScLeave { handle: h }.to_packet()));
            }
            self.players.get_mut(&handle).unwrap().visible = now_visible;
        }
        for (handle, packet) in outgoing {
            let _ = self.players[&handle].tx.send(packet);
        }
        self.sync_restoration_audiences(self.cast_clock());
    }

    /// Envoie un paquet au joueur et à tous ceux qui le voient.
    pub fn broadcast_around(&self, handle: u32, packet: &RawPacket, include_self: bool) {
        for p in self.players.values() {
            if (include_self && p.handle == handle) || p.visible.contains(&handle) {
                let _ = p.tx.send(packet.clone());
            }
        }
    }

    pub fn broadcast_all(&self, packet: &RawPacket) {
        for p in self.players.values() {
            let _ = p.tx.send(packet.clone());
        }
    }

    pub fn send_to(&self, handle: u32, packet: RawPacket) {
        if let Some(p) = self.players.get(&handle) {
            let _ = p.tx.send(packet);
        }
    }

    /// Message système (canal NOTICE) à un joueur.
    pub fn notify(&self, handle: u32, text: &str) {
        self.send_to(
            handle,
            msg::ScChat { sender: "@NOTICE".into(), chat_type: msg::chat_type::NOTICE, message: text.to_string() }.to_packet(),
        );
    }

    /// Téléporte un joueur (TS_SC_WARP) et synchronise immédiatement ses observateurs.
    pub fn teleport(&mut self, handle: u32, x: f32, y: f32, z: f32) {
        self.cancel_restoration(handle);
        if !self.players.contains_key(&handle) { return; }
        let previous_viewers: Vec<u32> = self.players.values()
            .filter(|p| p.visible.contains(&handle)).map(|p| p.handle).collect();
        let p = self.players.get_mut(&handle).unwrap();
        p.motion = Motion::at(x, y);
        p.z = z;
        let _ = p.tx.send(msg::ScWarp { x, y, z, layer: p.layer }.to_packet());
        // Send LEAVE/ENTER immediately to viewers losing/gaining this player.
        self.update_visibility();
        // Viewers remaining nearby need a fresh position too; WARP addresses only its owner.
        let packets = self.enter_packets(handle, self.now());
        for viewer in previous_viewers {
            if self.players.get(&viewer).is_some_and(|p| p.visible.contains(&handle)) {
                for packet in &packets { self.send_to(viewer, packet.clone()); }
            }
        }
    }

    /// Server-authoritative phase transition; ordinary gameplay cannot select arbitrary layers.
    pub fn change_layer(&mut self, handle: u32, layer: u8) -> bool {
        self.cancel_restoration(handle);
        let now = self.now();
        let Some(player) = self.players.get_mut(&handle) else { return false };
        if player.layer == layer { return true; }
        let (x, y) = player.motion.position(now);
        let z = player.z;
        player.layer = layer;
        player.attack_target = None;
        for monster in self.monsters.values_mut() {
            if monster.target == Some(handle) {
                monster.target = None;
                monster.motion.settle(now);
            }
        }
        self.teleport(handle, x, y, z);
        true
    }

    /// Met à jour l'apparence équipée d'un joueur et la diffuse (TS_SC_WEAR_INFO).
    pub fn set_wear(&mut self, handle: u32, wear: [i32; game::WEAR_SLOTS]) {
        if let Some(p) = self.players.get_mut(&handle) {
            p.wear = wear;
            let packet = Self::wear_packet(p);
            self.broadcast_around(handle, &packet, true);
        }
    }

    pub(crate) fn hpmp_packet(handle: u32, hp: i32, max_hp: i32, mp: i32, max_mp: i32, add_hp: i32) -> RawPacket {
        game::ScHpMp { handle, add_hp, hp, max_hp, add_mp: 0, mp, max_mp, need_to_display: add_hp != 0 }.to_packet()
    }

    /// Apply level-derived stats and publish the same authoritative state to all viewers.
    pub fn set_player_level(&mut self, handle: u32, level: u8, job_level: i32) -> bool {
        let Some(player) = self.players.get_mut(&handle) else { return false };
        player.base_max_hp = crate::gameplay::max_hp_for(level);
        player.base_max_mp = crate::gameplay::max_mp_for(level);
        let (hp, mp) = (player.base_max_hp, player.base_max_mp);
        let vitals = (self.stat(handle, Stat::MaxHp, hp).max(1), self.stat(handle, Stat::MaxMp, mp).max(1));
        let player = self.players.get_mut(&handle).unwrap();
        (player.max_hp, player.max_mp) = vitals;
        player.hp = player.max_hp;
        player.mp = player.max_mp;
        player.attack = crate::gameplay::attack_for(level);
        player.defence = crate::gameplay::defence_for(level);
        let creature = &mut player.enter.creature;
        creature.level = level as i32;
        creature.hp = player.hp;
        creature.max_hp = player.max_hp;
        creature.mp = player.mp;
        creature.max_mp = player.max_mp;
        let hpmp = Self::hpmp_packet(handle, player.hp, player.max_hp, player.mp, player.max_mp, 0);
        self.broadcast_around(handle, &game::ScLevelUpdate { handle, level: level as i32, job_level }.to_packet(), true);
        self.broadcast_around(handle, &hpmp, true);
        self.send_to(handle, msg::ScProperty { handle, name: "lv".into(), value: level as i64, text: None }.to_packet());
        self.publish_stats(handle);
        self.party_level(handle);
        self.guild_level(handle);
        true
    }

    // ───────────────────────── Combat ─────────────────────────

    pub fn start_attack(&mut self, attacker: u32, target: u32) -> bool {
        let alive = self.monsters.get(&target).is_some_and(|m| m.alive())
            && self.players.get(&attacker).is_some_and(|p| p.hp > 0)
            && self.can_see(attacker, target, self.now());
        if alive {self.cancel_restoration(attacker);}
        if let Some(p) = self.players.get_mut(&attacker) {
            p.attack_target = alive.then_some(target);
        }
        if !alive {
            self.send_to(attacker, game::ScCantAttack { attacker, target, reason: 1 }.to_packet());
        }
        alive
    }

    pub fn stop_attack(&mut self, attacker: u32) {
        if let Some(p) = self.players.get_mut(&attacker) {
            p.attack_target = None;
        }
    }

    /// Tick de jeu : combat, poursuite, mort et réapparition des monstres, régénération.
    pub fn tick(&mut self) {
        let now = self.now();
        self.tick_restorations(self.cast_clock());
        self.tick_spells();
        self.tick_states(now);
        self.tick_player_attacks(now);
        self.tick_monsters(now);
        self.tick_tamings(now);
        self.tick_ground(now);
        self.tick_summons(now);
        if now.saturating_sub(self.last_regen) >= REGEN_INTERVAL {
            self.last_regen = now;
            self.tick_regen(now);
            self.regen_summons(now);
        }
        self.update_visibility();
        self.tick_party_positions(now);
        self.publish_parties();
    }

    fn tick_player_attacks(&mut self, now: u32) {
        let attackers: Vec<(u32, u32)> = self
            .players
            .values()
            .filter(|p| p.attack_target.is_some() && now >= p.next_attack && p.hp > 0)
            .map(|p| (p.handle, p.attack_target.unwrap()))
            .collect();
        for (ph, mh) in attackers {
            if !self.can_see(ph, mh, now) {
                self.players.get_mut(&ph).unwrap().attack_target = None;
                continue;
            }
            let ppos = self.players[&ph].motion.position(now);
            let Some(m) = self.monsters.get(&mh).filter(|m| m.alive()) else {
                self.players.get_mut(&ph).unwrap().attack_target = None;
                continue;
            };
            if dist(ppos, m.motion.position(now)) > m.info.attack_range + 45.0 {
                continue; // le client rapproche le joueur de sa cible
            }
            let attack = self.power_of(ph, false);
            let delay = self.attack_delay(ph, PLAYER_ATTACK_DELAY);
            let defence = self.mods(mh);
            let (p_hp, p_mp) = {
                let p = self.players.get_mut(&ph).unwrap();
                p.next_attack = now + delay;
                p.last_combat = now;
                (p.hp, p.mp)
            };
            let m = self.monsters.get_mut(&mh).unwrap();
            let damage = roll_damage(attack, defence.apply(Stat::Defence, m.info.defence));
            m.hp = (m.hp - damage).max(0);
            if m.target.is_none() {
                m.target = Some(ph);
            }
            let (m_hp, m_max, m_mp) = (m.hp, m.info.hp, m.info.mp);
            let event = game::ScAttackEvent {
                attacker: ph,
                target: mh,
                attack_speed: 100,
                attack_delay: (delay * 10).min(u32::from(u16::MAX)) as u16,
                attack_action: game::attack_action::ATTACK,
                attack_flag: 0,
                attacks: vec![AttackInfo {
                    damage,
                    target_hp: m_hp as i64,
                    target_mp: m_mp,
                    attacker_hp: p_hp as i64,
                    attacker_mp: p_mp,
                    ..Default::default()
                }],
            }
            .to_packet();
            self.broadcast_around(ph, &event, true);
            self.broadcast_around(mh, &Self::hpmp_packet(mh, m_hp, m_max, m_mp, m_mp, -damage), false);
            self.wake(mh);
            if m_hp == 0 {
                self.kill_monster(mh, ph, now);
            }
        }
    }

    pub(crate) fn kill_monster(&mut self, mh: u32, killer: u32, now: u32) {
        self.resolve_taming(mh);
        self.clear_states(mh);
        let Some(m) = self.monsters.get_mut(&mh) else { return };
        m.dead_since = Some(now);
        m.corpse_consumed=false;m.corpse_generation=m.corpse_generation.saturating_add(1);
        m.target = None;
        m.motion.settle(now);
        let info = m.info.clone();
        let corpse_at = m.motion.position(now);
        for p in self.players.values_mut() {
            if p.attack_target == Some(mh) {
                p.attack_target = None;
            }
        }
        let gold = if info.gold_max > 0 {
            info.gold_min as i64 + (rand::random::<u32>() % (info.gold_max - info.gold_min + 1).max(1) as u32) as i64
        } else {
            0
        };
        let summon = self.summons.values().find(|s| s.master == killer && s.hp > 0).map(|s| s.handle - crate::summons::SUMMON_HANDLE_BASE);
        // Groupe : EXP et JP partagés, crédit de quête pour chacun ; rupees et créature au tueur.
        for (h, exp, jp) in self.party_shares(killer, info.exp.max(1), info.jp) {
            let (gold, summon) = if h == killer { (gold, summon) } else { (0, None) };
            if let Some(p) = self.players.get(&h) {
                let _ = p.events.send(WorldEvent::Reward { exp, jp, gold, monster: info.name.clone(), monster_id: info.id, summon });
            }
        }
        self.drop_monster_loot(mh, info.id, corpse_at, killer);
    }

    fn tick_monsters(&mut self, now: u32) {
        let handles: Vec<u32> = self.monsters.keys().copied().collect();
        for mh in handles {
            let m = &self.monsters[&mh];
            // Réapparition.
            if let Some(t) = m.dead_since {
                if now.saturating_sub(t) >= m.respawn_secs * 100 {
                    let m = self.monsters.get_mut(&mh).unwrap();
                    m.dead_since = None;
                    m.corpse_consumed=false;
                    m.hp = m.info.hp;
                    m.motion = Motion::at(m.home.0, m.home.1);
                }
                continue;
            }
            let Some(target) = m.target else { continue };
            // Cible : un joueur ou une créature invoquée, vivants et sur la couche des monstres.
            let victim = match self.players.get(&target) {
                Some(p) => (p.hp > 0 && p.layer == 0).then(|| p.motion.position(now)),
                None => self.summons.get(&target).filter(|s| s.hp > 0 && s.layer == 0).map(|s| s.motion.position(now)),
            };
            let Some(ppos) = victim else {
                self.monsters.get_mut(&mh).unwrap().target = None;
                continue;
            };
            let mpos = m.motion.position(now);
            let d = dist(ppos, mpos);
            if d > self.visibility_distance * 1.5 {
                // Trop loin : le monstre abandonne, rentre et perd ses états.
                self.clear_states(mh);
                let m = self.monsters.get_mut(&mh).unwrap();
                m.target = None;
                m.hp = m.info.hp;
                let home = m.home;
                m.motion = Motion { x: mpos.0, y: mpos.1, start_time: now, points: vec![MovePoint { x: home.0, y: home.1 }], speed: m.info.run_speed };
                if let Some(packet) = Self::move_packet(mh, 0, &self.monsters[&mh].motion, now) {
                    self.broadcast_around(mh, &packet, false);
                }
                continue;
            }
            let control = self.control(mh);
            if d > m.info.attack_range {
                if now >= m.next_chase && !control.no_move {
                    // Un ralentissement ne fige pas complètement : le client exige une vitesse non nulle.
                    let run_speed = self.stat(mh, Stat::MoveSpeed, m.info.run_speed as i32).max(1) as f32;
                    let m = self.monsters.get_mut(&mh).unwrap();
                    m.next_chase = now + 100;
                    // S'arrête à portée d'attaque du joueur.
                    let t = ((d - m.info.attack_range * 0.8) / d).clamp(0.0, 1.0);
                    let dest = MovePoint { x: mpos.0 + (ppos.0 - mpos.0) * t, y: mpos.1 + (ppos.1 - mpos.1) * t };
                    m.motion = Motion { x: mpos.0, y: mpos.1, start_time: now, points: vec![dest], speed: run_speed };
                    if let Some(packet) = Self::move_packet(mh, 0, &self.monsters[&mh].motion, now) {
                        self.broadcast_around(mh, &packet, false);
                    }
                }
                continue;
            }
            if now < m.next_attack || control.no_action {
                continue;
            }
            let (base_attack, m_hp, m_mp) = (m.info.attack, m.hp, m.info.mp);
            let attack = self.stat(mh, Stat::Attack, base_attack);
            let delay = self.attack_delay(mh, MONSTER_ATTACK_DELAY);
            self.monsters.get_mut(&mh).unwrap().next_attack = now + delay;
            if !self.players.contains_key(&target) {
                self.hit_summon(mh, target, attack, delay, now);
                continue;
            }
            let defence = self.stat(target, Stat::Defence, self.players[&target].defence);
            let p = self.players.get_mut(&target).unwrap();
            let damage = roll_damage(attack, defence);
            p.hp = (p.hp - damage).max(0);
            p.last_combat = now;
            let (p_hp, p_max, p_mp, p_mmax) = (p.hp, p.max_hp, p.mp, p.max_mp);
            let event = game::ScAttackEvent {
                attacker: mh,
                target,
                attack_speed: 100,
                attack_delay: (delay * 10).min(u32::from(u16::MAX)) as u16,
                attack_action: game::attack_action::ATTACK,
                attack_flag: 0,
                attacks: vec![AttackInfo {
                    damage,
                    target_hp: p_hp as i64,
                    target_mp: p_mp,
                    attacker_hp: m_hp as i64,
                    attacker_mp: m_mp,
                    ..Default::default()
                }],
            }
            .to_packet();
            self.broadcast_around(target, &event, true);
            self.broadcast_around(target, &Self::hpmp_packet(target, p_hp, p_max, p_mp, p_mmax, -damage), true);
            if p_hp == 0 {
                let p = self.players.get_mut(&target).unwrap();
                (p.dead_since, p.attack_target) = (Some(now), None);
                let _ = p.events.send(WorldEvent::Died);
                self.monsters.get_mut(&mh).unwrap().target = None;
                self.dismount(target);
            }
        }
    }

    fn tick_regen(&mut self, now: u32) {
        let mut packets = Vec::new();
        for p in self.players.values_mut() {
            if p.hp <= 0 || now.saturating_sub(p.last_combat) < 500 || (p.hp >= p.max_hp && p.mp >= p.max_mp) {
                continue;
            }
            let add = (p.max_hp / 20).max(1);
            p.hp = (p.hp + add).min(p.max_hp);
            p.mp = (p.mp + (p.max_mp / 20).max(1)).min(p.max_mp);
            packets.push((p.handle, Self::hpmp_packet(p.handle, p.hp, p.max_hp, p.mp, p.max_mp, 0)));
        }
        for (h, packet) in packets {
            self.broadcast_around(h, &packet, true);
        }
    }

    /// Joueurs morts depuis plus de `delay` centièmes : à ressusciter d'office (une seule fois).
    pub(crate) fn tick_dead(&mut self, now: u32, delay: u32) {
        if delay == 0 {
            return;
        }
        for p in self.players.values_mut() {
            if p.hp <= 0 && p.dead_since.is_some_and(|t| now.saturating_sub(t) >= delay) {
                p.dead_since = None;
                let _ = p.events.send(WorldEvent::AutoResurrect);
            }
        }
    }

    /// Résurrection sur place : PV/PM au maximum [D]. Le client se relève sur un 509 aux PV positifs.
    pub fn revive_here(&mut self, handle: u32) -> bool {
        let Some(p) = self.players.get_mut(&handle).filter(|p| p.hp <= 0) else { return false };
        (p.hp, p.mp, p.attack_target, p.dead_since) = (p.max_hp, p.max_mp, None, None);
        (p.enter.creature.hp, p.enter.creature.mp) = (p.hp, p.mp);
        let packet = Self::hpmp_packet(handle, p.hp, p.max_hp, p.mp, p.max_mp, 0);
        self.broadcast_around(handle, &packet, true);
        true
    }

    /// Résurrection après la mort : PV/PM au maximum, renvoi au point indiqué.
    pub fn revive(&mut self, handle: u32, x: f32, y: f32) {
        if !self.players.contains_key(&handle) { return; }
        if let Some(p) = self.players.get_mut(&handle) {
            p.hp = p.max_hp;
            p.mp = p.max_mp;
            p.attack_target = None;
            p.dead_since = None;
            (p.enter.creature.hp, p.enter.creature.mp) = (p.hp, p.mp);
            let packet = Self::hpmp_packet(handle, p.hp, p.max_hp, p.mp, p.max_mp, 0);
            self.broadcast_around(handle, &packet, true);
        }
        let now = self.now();
        for monster in self.monsters.values_mut() {
            if monster.target == Some(handle) {
                monster.target = None;
                monster.motion.settle(now);
            }
        }
        self.teleport(handle, x, y, 0.0);
    }

    pub fn monster_count(&self) -> usize {
        self.monsters.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_world() -> (World, Vec<tokio::sync::mpsc::UnboundedReceiver<RawPacket>>) {
        let mut world = World {
            parties:Default::default(),guilds:Default::default(),socials:Default::default(),tamings:Default::default(),party_clients:HashSet::new(),party_sent:HashMap::new(),
            started: Instant::now(), players: HashMap::new(), npcs: HashMap::new(), monsters: HashMap::new(),
            next_handle: 3, next_monster_handle: MONSTER_HANDLE_BASE, visibility_distance: 540.0,
            max_online: 0, last_regen: 0, trades: Default::default(), states: Default::default(), spells: Default::default(), summons: Default::default(), ground: Default::default(), loot: Default::default(), casts:HashMap::new(),cast_cooldowns:HashMap::new(),item_cooldowns:HashMap::new(),
        };
        let mut receivers = Vec::new();
        for handle in [1, 2] {
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            receivers.push(rx);
            world.players.insert(handle, PlayerEntity {
                handle, guid: handle, account_id: handle, name: format!("Player{handle}"), gm_level: 0,
                z: 0.0, layer: 0, motion: Motion::at(0.0, 0.0), enter: PlayerEnterInfo::default(),
                wear: [0; game::WEAR_SLOTS], tx, events: tokio::sync::mpsc::unbounded_channel().0,
                visible: if handle == 2 { HashSet::from([1]) } else { HashSet::new() },
                hp: 50, max_hp: 100, mp: 20, max_mp: 50, base_max_hp: 100, base_max_mp: 50, profile: Default::default(), attack: 16, defence: 6, move_speed:120,
                attack_target: None, next_attack: 0, last_combat: 0, dead_since: None,
            });
        }
        (world, receivers)
    }

    #[test]
    fn level_change_synchronizes_owner_observer_and_future_enter_packets() {
        let (mut world, mut receivers) = test_world();
        assert!(world.set_player_level(1, 2, 7));
        for rx in &mut receivers {
            let level = game::ScLevelUpdate::from_packet(&rx.try_recv().unwrap()).unwrap();
            assert_eq!((level.handle, level.level, level.job_level), (1, 2, 7));
            let hpmp = game::ScHpMp::from_packet(&rx.try_recv().unwrap()).unwrap();
            assert_eq!((hpmp.handle, hpmp.hp, hpmp.max_hp, hpmp.mp, hpmp.max_mp), (1, 120, 120, 60, 60));
        }
        let property = msg::ScProperty::from_packet(&receivers[0].try_recv().unwrap()).unwrap();
        assert_eq!((property.name.as_str(), property.value), ("lv", 2));
        let stats=msg::ScStatInfo::from_packet(&receivers[0].try_recv().unwrap()).unwrap().combat_stats().unwrap();
        assert_eq!(stats,msg::CombatStats{attack:20,defence:8,move_speed:120});
        assert!(receivers[0].try_recv().is_err());
        assert!(receivers[1].try_recv().is_err());
        world.query(2, 1);
        let enter = msg::ScEnter::from_packet(&receivers[1].try_recv().unwrap()).unwrap();
        let EnterKind::Player(player) = enter.kind else { panic!("expected player ENTER") };
        assert_eq!((player.creature.level, player.creature.hp, player.creature.max_hp, player.creature.mp, player.creature.max_mp),
            (2, 120, 120, 60, 60));
        assert!(!world.set_player_level(99, 2, 1));
    }

    #[test]
    fn owner_stat_snapshot_uses_live_combat_fields_and_retains_other_payload_bytes() {
        let (mut world,mut receivers)=test_world();
        for level in [1u8,2,10,200] {
            let player=world.players.get_mut(&1).unwrap();
            player.enter.creature.level=i32::from(level);
            player.attack=crate::gameplay::attack_for(level);
            player.defence=crate::gameplay::defence_for(level);
            player.move_speed=123;
            let before=(player.hp,player.mp,player.max_hp,player.max_mp);
            assert_eq!(player.motion.speed,0.,"fixture must be stationary");
            let legacy=msg::ScStatInfo::from_stats(1,&msg::BasicStats {
                attributes:[10;7],attack:10+i32::from(level)*2,defence:5+i32::from(level),
                magic_point:10+i32::from(level)*2,magic_defence:5+i32::from(level),move_speed:123,
                attack_speed:100,attack_range:50,
            },0);
            world.publish_stats(1);
            let packet=receivers[0].try_recv().unwrap();assert_eq!(packet.to_bytes().len(),110);
            let stat=msg::ScStatInfo::from_packet(&packet).unwrap();
            let actual=stat.combat_stats().unwrap();let player=&world.players[&1];
            assert_eq!(actual,msg::CombatStats{attack:player.attack,defence:player.defence,move_speed:123});
            for i in 0..98 {if !(20..24).contains(&i) && !(28..32).contains(&i) {assert_eq!(stat.stats[i],legacy.stats[i],"unconfirmed field changed at {i}");}}
            assert_eq!((player.hp,player.mp,player.max_hp,player.max_mp),before);
            assert!(receivers[0].try_recv().is_err()&&receivers[1].try_recv().is_err());
        }
        // Reading live fields also covers future authoritative modifiers without
        // silently recalculating a different formula in the notification path.
        let player=world.players.get_mut(&1).unwrap();player.attack=777;player.defence=333;player.move_speed=91;
        world.publish_stats(1);
        assert_eq!(msg::ScStatInfo::from_packet(&receivers[0].try_recv().unwrap()).unwrap().combat_stats(),Some(msg::CombatStats{attack:777,defence:333,move_speed:91}));
        assert!(receivers[1].try_recv().is_err());
    }

    #[test]
    fn owner_queries_refresh_stats_after_warp_without_healing_or_observer_disclosure() {
        let (mut world,mut receivers)=test_world();
        for _ in 0..2 {
            world.query(1,1);
            let packets:Vec<_>=std::iter::from_fn(||receivers[0].try_recv().ok()).collect();
            assert_eq!(packets.iter().map(|p|p.id).collect::<Vec<_>>(),vec![msg::ScEnter::ID,game::ScWearInfo::ID,msg::ScStatInfo::ID]);
            let stats=msg::ScStatInfo::from_packet(packets.last().unwrap()).unwrap().combat_stats().unwrap();
            assert_eq!(stats,msg::CombatStats{attack:16,defence:6,move_speed:120});
            assert!(receivers[1].try_recv().is_err());
        }
        world.teleport(1,50.,0.,0.);
        for rx in &mut receivers {while rx.try_recv().is_ok(){}}
        let player=world.players.get_mut(&1).unwrap();player.attack=99;player.defence=18;player.move_speed=77;
        let before=(player.hp,player.mp,player.max_hp,player.max_mp);assert_eq!(player.motion.speed,0.);
        world.query(1,1);
        let packets:Vec<_>=std::iter::from_fn(||receivers[0].try_recv().ok()).collect();
        let enter=msg::ScEnter::from_packet(&packets[0]).unwrap();assert_eq!((enter.x,enter.y),(50.,0.));
        let stats=msg::ScStatInfo::from_packet(packets.last().unwrap()).unwrap().combat_stats().unwrap();
        assert_eq!(stats,msg::CombatStats{attack:99,defence:18,move_speed:77});
        let player=&world.players[&1];assert_eq!((player.hp,player.mp,player.max_hp,player.max_mp),before);
        world.query(2,1);
        let packets:Vec<_>=std::iter::from_fn(||receivers[1].try_recv().ok()).collect();
        assert!(packets.iter().any(|p|p.id==msg::ScEnter::ID));
        assert!(packets.iter().all(|p|p.id!=msg::ScStatInfo::ID),"peer QUERY disclosed private combat stats");
        world.publish_stats(99);assert!(receivers[0].try_recv().is_err()&&receivers[1].try_recv().is_err());
    }

    #[tokio::test]
    async fn replaced_or_removed_session_cannot_query_private_stats_or_touch_its_replacement() {
        for replacement in 0..3 {
            let (mut session,mut old_rx)=isolated_session(None);session.ctx.chars.close().await;
            let (new_tx,mut new_rx)=tokio::sync::mpsc::unbounded_channel();
            {
                let mut world=session.ctx.world.lock().unwrap();
                if replacement==2 {world.remove_player(1);} else {
                    let player=world.players.get_mut(&1).unwrap();player.tx=new_tx;
                    if replacement==0 {player.guid=999;} else {player.account_id=999;}
                    player.attack=101;player.defence=202;
                }
            }
            let character=session.in_game.as_ref().unwrap().character.clone();
            session.handle_gameplay(game::Handle::<{game::id::TS_CS_QUERY}>(1).to_packet()).await.unwrap();
            assert!(old_rx.try_recv().is_err()&&new_rx.try_recv().is_err(),"stale identity caused a stat publication");
            let world=session.ctx.world.lock().unwrap();
            if replacement==2 {assert!(!world.players.contains_key(&1));} else {
                let player=&world.players[&1];assert_eq!((player.attack,player.defence),(101,202));
                assert_eq!((player.guid,player.account_id),if replacement==0 {(999,1)} else {(1,999)});
            }
            assert_eq!(session.in_game.as_ref().unwrap().character.extra,character.extra);
        }
    }

    #[test]
    fn party_state_requires_opt_in_consent_and_stays_private_across_layers_and_logout() {
        use crate::party::{Action,Store};
        use rz_proto::party::{ScPartyState,SC_PARTY_STATE,VERSION};
        let (mut world,mut receivers)=test_world();
        let (mut other,_)=test_world();let mut outsider=other.players.remove(&1).unwrap();
        let (tx,mut outsider_rx)=tokio::sync::mpsc::unbounded_channel();
        outsider.handle=3;outsider.guid=3;outsider.name="Outsider".into();outsider.tx=tx;world.add_player(outsider);
        for p in world.players.values_mut() {p.enter.creature.level=1;}
        world.update_visibility();
        for rx in &mut receivers {while rx.try_recv().is_ok(){}}while outsider_rx.try_recv().is_ok(){}
        world.publish_parties();assert!(receivers.iter_mut().all(|rx|rx.try_recv().is_err()));
        world.enable_party(1,VERSION+1);assert!(receivers[0].try_recv().is_err());
        world.enable_party(1,VERSION);world.enable_party(2,VERSION);
        for rx in &mut receivers {assert_eq!(ScPartyState::from_packet(&rx.try_recv().unwrap()).unwrap(),ScPartyState::default());}
        assert!(outsider_rx.try_recv().is_err());
        // Sans groupe, l'invitation en crée un d'un seul membre.
        let stores=world.party_action(1,Action::Invite("Player2".into()));
        assert!(matches!(stores.as_slice(),[Store::Create{leader:1,..}]));
        let pending:Vec<_>=std::iter::from_fn(||receivers[1].try_recv().ok()).collect();
        let state=ScPartyState::from_packet(pending.iter().find(|p|p.id==SC_PARTY_STATE).unwrap()).unwrap();
        assert_eq!(state.invite.unwrap().inviter,1);assert!(state.members.is_empty());
        // Un client de l'extension ne reçoit pas les textes @PARTY du client SFrame.
        assert!(pending.iter().filter(|p|p.id==msg::id::TS_SC_CHAT).all(|p|msg::ScChat::from_packet(p).unwrap().chat_type!=100));
        world.party_action(2,Action::Accept);
        for rx in &mut receivers {
            let packets:Vec<_>=std::iter::from_fn(||rx.try_recv().ok()).collect();
            let state=ScPartyState::from_packet(packets.iter().rev().find(|p|p.id==SC_PARTY_STATE).unwrap()).unwrap();
            assert_eq!(state.members.len(),2);assert_eq!(state.leader,1);assert!(state.invite.is_none());
        }
        world.party_action(2,Action::Disband);assert!(world.parties.group(1).is_some());
        world.players.get_mut(&2).unwrap().hp=25;world.players.get_mut(&2).unwrap().mp=4;
        world.change_layer(2,1);world.publish_parties();
        let packets:Vec<_>=std::iter::from_fn(||receivers[0].try_recv().ok()).collect();
        let state=ScPartyState::from_packet(packets.iter().rev().find(|p|p.id==SC_PARTY_STATE).unwrap()).unwrap();
        assert_eq!((state.members[1].hp,state.members[1].mp,state.members[1].layer),(25,4,1));
        assert!(!world.can_see(1,2,world.now()));
        for rx in &mut receivers {while rx.try_recv().is_ok(){}}while outsider_rx.try_recv().is_ok(){}
        world.party_chat(1,"private group message");
        for rx in &mut receivers {assert_eq!(msg::ScChat::from_packet(&rx.try_recv().unwrap()).unwrap().message,"private group message");}
        assert!(outsider_rx.try_recv().is_err());
        world.party_chat(3,"injected outsider message");assert!(receivers.iter_mut().all(|rx|rx.try_recv().is_err()));
        world.remove_player(1);
        // Le joueur 1 reste membre hors ligne ; l'extension n'affiche qu'un groupe d'au moins deux connectés.
        let packets:Vec<_>=std::iter::from_fn(||receivers[1].try_recv().ok()).collect();
        assert_eq!(ScPartyState::from_packet(packets.iter().find(|p|p.id==SC_PARTY_STATE).unwrap()).unwrap(),ScPartyState::default());
        assert_eq!(world.parties.group(1).unwrap().members.len(),2);
        assert!(!world.party_clients.contains(&1));assert!(!world.party_sent.contains_key(&1));
    }

    #[test]
    fn sframe_party_texts_follow_the_client_protocol_and_exp_is_shared() {
        use crate::party::Action;
        let (mut world,mut receivers)=test_world();
        for p in world.players.values_mut() {p.enter.creature.level=10;}
        world.update_visibility();
        fn party_texts(rx:&mut tokio::sync::mpsc::UnboundedReceiver<RawPacket>)->Vec<String>{
            std::iter::from_fn(||rx.try_recv().ok()).filter(|p|p.id==msg::id::TS_SC_CHAT).map(|p|msg::ScChat::from_packet(&p).unwrap())
                .filter(|c|c.sender=="@PARTY"&&c.chat_type==100).map(|c|c.message).collect()
        }
        for rx in &mut receivers {party_texts(rx);}
        world.party_action(1,Action::Create("Fiers".into()));
        let t=party_texts(&mut receivers[0]);
        assert_eq!(t[0],"CREATE|Fiers|Player1|0");
        assert!(t[1].starts_with("PINFO|1|Fiers|Player1|0|0|0|0|1|Player1|10|"),"{}",t[1]);
        world.party_action(1,Action::Invite("Player2".into()));
        let t=party_texts(&mut receivers[1]);
        let f:Vec<&str>=t[0].split('|').collect();
        assert_eq!(&f[..4],["INVITE","Player1","Fiers","1"]);
        let key:u32=f[4].parse().unwrap();
        // Une clé fausse est refusée sans consommer l'invitation.
        world.party_action(2,Action::Respond{party:1,key:Some(key.wrapping_add(1))});
        assert!(world.parties.group(2).is_none());
        world.party_action(2,Action::Respond{party:1,key:Some(key)});
        assert_eq!(party_texts(&mut receivers[0])[0],"JOIN|Fiers|Player2");
        let t=party_texts(&mut receivers[1]);
        assert!(t[0].starts_with("PINFO|1|Fiers|Player1|")&&t[0].split('|').count()==8+18,"{}",t[0]);
        // Même niveau, deux membres : moitié chacun (coefficient 1,0).
        let mut shares=world.party_shares(1,100,10);shares.sort();
        assert_eq!(shares,vec![(1,50,5),(2,50,5)]);
        world.set_player_level(2,11,1);
        assert!(party_texts(&mut receivers[0]).contains(&"CHANGE_LEVEL|Player2|11".to_string()));
        assert!(party_texts(&mut receivers[1]).contains(&"CHANGE_LEVEL|Player2|11".to_string()));
        world.party_action(2,Action::Leave);
        assert_eq!(party_texts(&mut receivers[1])[0],"DESTROY|Fiers|0");
        assert_eq!(party_texts(&mut receivers[0])[0],"LEAVE|Player2|0");
        assert_eq!(world.party_shares(1,100,10),vec![(1,100,10)]);
    }

    #[test]
    fn sframe_guild_texts_follow_the_client_protocol() {
        use crate::guild::Action;
        let (mut world,mut receivers)=test_world();
        for p in world.players.values_mut() {p.enter.creature.level=10;}
        fn guild_texts(rx:&mut tokio::sync::mpsc::UnboundedReceiver<RawPacket>)->Vec<String>{
            std::iter::from_fn(||rx.try_recv().ok()).filter(|p|p.id==msg::id::TS_SC_CHAT).map(|p|msg::ScChat::from_packet(&p).unwrap())
                .filter(|c|c.sender=="@GUILD"&&c.chat_type==110).map(|c|c.message).collect()
        }
        for rx in &mut receivers {guild_texts(rx);}
        world.guild_action(1,Action::Create("Fiers".into()));
        assert_eq!(guild_texts(&mut receivers[0]),["CREATE|Fiers","GINFO|1|Fiers|Player1|0||0|0|","GMEMBER|1|Player1|10|0|7|0|0|0|0|1"]);
        assert_eq!(world.players[&1].enter.guild_id,1);
        // Nom déjà pris : code d'erreur affiché par le client.
        world.guild_action(2,Action::Create("fiers".into()));
        assert_eq!(guild_texts(&mut receivers[1]),["ALREADY_EXIST"]);
        world.guild_action(1,Action::Invite("Player2".into()));
        let t=guild_texts(&mut receivers[1]);
        let f:Vec<&str>=t[0].split('|').collect();
        assert_eq!(&f[..4],["INVITE","Player1","Fiers","1"]);
        let key:u32=f[4].parse().unwrap();
        world.guild_action(2,Action::Respond{guild:1,key:Some(key)});
        assert_eq!(guild_texts(&mut receivers[1]),["JOIN|Fiers","GINFO|1|Fiers|Player1|0||0|0|","GMEMBER|1|Player1|10|0|7|0|0|0|0|1","GMEMBER|2|Player2|10|0|1|0|0|0|0|1"]);
        assert_eq!(guild_texts(&mut receivers[0]),["NEW|Player2","GMEMBER|2|Player2|10|0|1|0|0|0|0|1"]);
        world.guild_action(1,Action::Notice("Bon jeu | à tous".into()));
        assert_eq!(guild_texts(&mut receivers[1]),["NOTICE|Bon jeu  à tous"]);
        world.set_player_level(2,11,1);
        for rx in &mut receivers {assert!(guild_texts(rx).contains(&"CHANGE_LEVEL|Player2|11".to_string()));}
        // Seul le chef exclut ; le chef ne quitte pas sa guilde.
        world.guild_action(2,Action::Kick("Player1".into()));
        assert_eq!(guild_texts(&mut receivers[1]),["ERROR_PERMISSION"]);
        world.guild_action(1,Action::Leave);
        assert_eq!(guild_texts(&mut receivers[0]),["ERROR_PERMISSION"]);
        world.guild_action(1,Action::Promote("Player2".into()));
        for rx in &mut receivers {
            assert_eq!(guild_texts(rx),["PROMOTE|Fiers|Player2","GMEMBER|2|Player2|11|0|7|0|0|0|0|1","GMEMBER|1|Player1|10|0|6|0|0|0|0|1"]);
        }
        world.guild_action(1,Action::Leave);
        assert_eq!(guild_texts(&mut receivers[0]),["LEAVE|Player1"]);
        assert_eq!(guild_texts(&mut receivers[1]),["LEAVE|Player1"]);
        assert_eq!(world.players[&1].enter.guild_id,0);
        world.guild_action(2,Action::Disband);
        assert_eq!(guild_texts(&mut receivers[1]),["DESTROY|Fiers"]);
        assert!(world.guilds.by_id(1).is_none()&&world.players[&2].enter.guild_id==0);
    }

    #[test]
    fn sframe_friend_texts_follow_the_client_protocol() {
        use crate::friend::{Action,Kind};
        let (mut world,mut receivers)=test_world();
        fn friend_texts(rx:&mut tokio::sync::mpsc::UnboundedReceiver<RawPacket>)->Vec<String>{
            std::iter::from_fn(||rx.try_recv().ok()).filter(|p|p.id==msg::id::TS_SC_CHAT).map(|p|msg::ScChat::from_packet(&p).unwrap())
                .filter(|c|c.sender=="@FRIEND"&&c.chat_type==140).map(|c|c.message).collect()
        }
        let target=Some((2,"Player2".to_string()));
        assert_eq!(world.friend_action(1,Action::Add(Kind::Friend,"player2".into()),target.clone()),
            [crate::friend::Store::Add{owner:1,other:2,flag:1}]);
        assert_eq!(friend_texts(&mut receivers[0]),["FLIST|Player2|1"]);
        assert!(world.friend_action(1,Action::Add(Kind::Friend,"Player2".into()),target.clone()).is_empty());
        assert!(world.friend_action(1,Action::Add(Kind::Friend,"Nobody".into()),None).is_empty());
        world.friend_action(2,Action::Add(Kind::Ignored,"Player1".into()),Some((1,"Player1".to_string())));
        assert_eq!(friend_texts(&mut receivers[1]),["DLIST|Player1"]);
        assert!(world.friend_ignores(2,1)&&!world.friend_ignores(1,2));
        // Déconnexion puis retour de Player2 : FSTATUS chez Player1, listes complètes chez Player2.
        let p2=world.remove_player(2).unwrap();
        assert_eq!(friend_texts(&mut receivers[0]),["FSTATUS|Player2|0"]);
        world.add_player(p2);
        assert_eq!(friend_texts(&mut receivers[0]),["FSTATUS|Player2|1"]);
        assert_eq!(friend_texts(&mut receivers[1]),["FLIST","DLIST|Player1"]);
        world.friend_action(1,Action::Remove(Kind::Friend,"PLAYER2".into()),None);
        assert_eq!(friend_texts(&mut receivers[0]),["FLIST"]);
        // Personnage supprimé : il quitte la liste noire de Player2.
        assert_eq!(world.friend_forget(1),[crate::friend::Store::Forget{guid:1}]);
        assert_eq!(friend_texts(&mut receivers[1]),["FLIST","DLIST"]);
    }

    fn isolated_session(skills:Option<rz_rappelz::skills::SkillBook>)->(crate::session::Session,tokio::sync::mpsc::UnboundedReceiver<RawPacket>) {
        use crate::{Ctx,Settings,session::{Session,InGame},gameplay::InvItem};
        use std::{sync::{Arc,Mutex,RwLock,atomic::AtomicU32},time::Duration};
        let (world,mut receivers)=test_world();let tx=world.players[&1].tx.clone();
        // No real database is reachable by this fixture; any SQL path is a test failure.
        let pool=rz_database::sqlx::mysql::MySqlPoolOptions::new().acquire_timeout(Duration::from_millis(20))
            .connect_lazy("mysql://unused:unused@127.0.0.1:1/unused").unwrap();
        let data=GameData {progression:None,restoration:None,skills,jobs:HashMap::new(),npcs:vec![],teleports:vec![],strings:rz_rappelz::dbcstore::StringTable::empty(),
            monsters:HashMap::new(),items:HashMap::new(),vendors:RwLock::new(HashMap::new()),monster_spawns:vec![],quests:Default::default(),creatures:Default::default(),spells:Default::default(),states:Default::default(),passives:Default::default(),consumables:Default::default()};
        let settings=Settings {realm_id:1,network_key:vec![],characters_per_realm:1,start_level:1,start_money:0,start_positions:[(0.0,0.0);3],
            region_size:180,cell_size:6,move_speed:120,summon_exp_rate:1.0,blank_cards:true,auto_resurrect:60,speed_scale:1.0,move_tolerance:60.0,save_interval:Duration::from_secs(60),player_limit:3,motd:String::new()};
        let ctx=Arc::new(Ctx {login:pool.clone(),chars:pool.clone(),world_db:pool,data,world:Mutex::new(world),settings,
            save_all:tokio::sync::broadcast::channel(4).0,shutdown:tokio::sync::watch::channel(false).0,
            character_guid:AtomicU32::new(1),item_guid:AtomicU32::new(99),creature_guid:AtomicU32::new(0)});
        let item=InvItem {guid:99,entry:500,count:7,slot:28};
        let character=rz_database::characters::Character {guid:1,account:1,level:1,health:100,power1:50,..Default::default()};
        let session=Session {ctx,addr:"127.0.0.1:1".parse().unwrap(),tx,account:None,gm_level:0,events_rx:None,dialog_npc:None,skill_catalog:None,storage_npc:None,
            in_game:Some(InGame {handle:1,character,items:vec![item],quests:Default::default(),pets:vec![],rename_ticket:None,creature_progress:Default::default(),client_settings:Default::default()})};
        (session,receivers.remove(0))
    }

    #[tokio::test]
    async fn ground_drop_of_unknown_item_is_refused_and_failed_sql_keeps_inventory_and_ground_empty() {
        let (mut session,mut rx)=isolated_session(None);
        // Objet inconnu : TS_SC_DROP_RESULT(échec), aucun accès SQL.
        session.handle_gameplay(game::CsDropItem {item_handle:123,count:1}.to_packet()).await.unwrap();
        let result=game::ScDropResult::from_packet(&rx.try_recv().unwrap()).unwrap();
        assert_eq!((result.item_handle,result.is_success),(123,false));assert!(rx.try_recv().is_err());
        // Échec SQL : l'erreur remonte, le sac est intact et rien n'est posé au sol.
        session.ctx.chars.close().await;
        let item_handle=session.in_game.as_ref().unwrap().items[0].handle();
        for count in [1,0,u32::MAX] {
            assert!(session.handle_gameplay(game::CsDropItem {item_handle,count}.to_packet()).await.is_err());
            let items=&session.in_game.as_ref().unwrap().items;
            assert_eq!(items.len(),1);assert_eq!((items[0].guid,items[0].entry,items[0].count,items[0].slot),(99,500,7,28));
            assert!(session.ctx.world.lock().unwrap().ground.items.is_empty());assert!(rx.try_recv().is_err());
        }
    }

    #[tokio::test]
    async fn leaving_applies_a_finished_trade_before_any_save() {
        let (mut session, mut rx) = isolated_session(None);
        session.ctx.chars.close().await;
        session.in_game.as_mut().unwrap().character.money = 100;
        let (events, queue) = tokio::sync::mpsc::unbounded_channel();
        session.events_rx = Some(queue);
        // La base a déjà retiré 30 rupees ; l'événement attend encore dans la file.
        events.send(WorldEvent::TradeApplied { lost: vec![(99, 3)], gained: vec![], gold_delta: -30 }).unwrap();
        session.settle_before_leaving().await.unwrap();
        let g = session.in_game.as_ref().unwrap();
        assert_eq!(g.character.money, 70, "la sauvegarde de départ réécrirait l'ancien or");
        assert_eq!(g.items[0].count, 3);
        while rx.try_recv().is_ok() {}
    }

    #[tokio::test]
    async fn leaving_waits_for_a_running_trade_and_receives_its_outcome() {
        let (mut session, _rx) = isolated_session(None);
        session.ctx.chars.close().await;
        session.in_game.as_mut().unwrap().character.money = 100;
        let (events, queue) = tokio::sync::mpsc::unbounded_channel();
        session.events_rx = Some(queue);
        let ctx = session.ctx.clone();
        ctx.world.lock().unwrap().trades.settling.insert(1);
        let other = ctx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(40)).await;
            let mut w = other.world.lock().unwrap();
            events.send(WorldEvent::TradeApplied { lost: vec![], gained: vec![], gold_delta: -100 }).unwrap();
            w.trades.settling.remove(&1);
        });
        session.settle_before_leaving().await.unwrap();
        assert_eq!(session.in_game.as_ref().unwrap().character.money, 0);
    }

    #[tokio::test]
    async fn uncertain_trade_leaves_without_saving_and_leaving_cancels_open_trades() {
        let (mut session, _rx) = isolated_session(None);
        session.ctx.chars.close().await;
        {
            let mut w = session.ctx.world.lock().unwrap();
            w.trades.requests.insert(2, 1);
        }
        session.settle_before_leaving().await.unwrap();
        assert!(session.ctx.world.lock().unwrap().trades.requests.is_empty());
        let (events, queue) = tokio::sync::mpsc::unbounded_channel();
        session.events_rx = Some(queue);
        events.send(WorldEvent::TradeUncertain).unwrap();
        assert!(session.settle_before_leaving().await.is_err());
        assert!(session.in_game.is_none(), "aucune sauvegarde possible");
    }

    fn spell_quote(kind: rz_rappelz::spells::SpellKind, cast: u32) -> rz_rappelz::spells::SpellQuote {
        use rz_rappelz::spells::{Allies, Reach, SpellKind};
        // Soins et bénédictions : la cible, joueur ou créature, quelle qu'elle soit.
        let allies = matches!(kind, SpellKind::Heal | SpellKind::Bless)
            .then_some(Allies { reach: Reach::Target, own: true, party: true, others: true, players: true, creatures: true });
        rz_rappelz::spells::SpellQuote { id: 2001, level: 1, kind, mp: 5, cast, cooldown: 1000, group: 77,
            range: Some(192.0), ratio: 1.0, flat: 0.0, hp_ratio: 0.0, state: None, area: None, hits: 1, self_only: false, toggle: None, stage: 401,
            creation: None, allies }
    }

    /// Paquets TAMING_INFO (mode, dompteur, cible) et textes @PARTY reçus.
    fn taming_seen(rx: &mut tokio::sync::mpsc::UnboundedReceiver<RawPacket>) -> (Vec<(u8, u32, u32)>, Vec<String>) {
        let (mut infos, mut texts) = (Vec::new(), Vec::new());
        while let Ok(p) = rx.try_recv() {
            if p.id == game::id::TS_SC_TAMING_INFO {
                let t = game::ScTamingInfo::from_packet(&p).unwrap();
                infos.push((t.mode, t.tamer, t.target));
            } else if p.id == msg::id::TS_SC_CHAT {
                let c = msg::ScChat::from_packet(&p).unwrap();
                if c.sender == "@PARTY" && c.chat_type == 100 {
                    texts.push(c.message);
                }
            }
        }
        (infos, texts)
    }

    #[test]
    fn taming_charms_a_monster_and_resolves_on_its_death() {
        use crate::taming::{refusal::*, Request};
        use game::taming_mode;
        use rz_rappelz::spells::SpellKind;
        let (mut world, mut receivers) = test_world();
        let plain = test_monster(&mut world);
        let [wolf, wolf2, wolf3, hurt] = [(); 4].map(|_| {
            let m = test_monster(&mut world);
            world.monsters.get_mut(&m).unwrap().info.taming_id = 2901;
            m
        });
        world.monsters.get_mut(&hurt).unwrap().hp -= 1;
        world.update_visibility();
        let (events, mut rewards) = tokio::sync::mpsc::unbounded_channel();
        world.players.get_mut(&1).unwrap().events = events;
        let card_of = |id: u32| (id == 2901).then_some(540_053);
        let blank = [(40, 540_001), (41, 540_053)];
        assert_eq!(world.taming_check(1, plain, &blank, card_of), Err(NOT_TAMABLE));
        assert_eq!(world.taming_check(1, wolf, &blank[..1], card_of), Err(NO_CARD));
        assert_eq!(world.taming_check(1, wolf, &blank, |_| Some(540_203)), Err(NO_CARD), "carte d'âme");
        assert_eq!(world.taming_check(1, hurt, &blank, card_of), Err(IN_COMBAT));
        assert_eq!(world.taming_check(1, wolf, &blank, card_of), Ok((41, 2901)));
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }

        // FIRE : charme, annonce, le monstre se retourne contre le dompteur.
        let tame = |bonus: f32| crate::spells::Action::Taming(Request { card: 41, creature: 2901, creature_name: "Loup Bleu".into(), bonus });
        world.begin_spell(1, 1, wolf, spell_quote(SpellKind::Taming, 0), tame(1.0), vec![]).unwrap();
        assert_eq!(taming_seen(&mut receivers[0]), (vec![(taming_mode::START, 1, wolf)], vec!["TAMING_START|Fixture".to_string()]));
        assert_eq!(taming_seen(&mut receivers[1]).0, vec![(taming_mode::START, 1, wolf)], "les témoins voient l'effet");
        assert_eq!(world.monsters[&wolf].target, Some(1));
        assert_eq!(world.taming_check(1, wolf, &blank, card_of), Err(SAME_TARGET));
        assert_eq!(world.taming_check(1, wolf2, &blank, card_of), Err(ALREADY_TAMING));
        assert_eq!(world.taming_check(2, wolf, &blank, card_of), Err(ALREADY_TAMING));

        // Mort du monstre, chance 1 : la carte 41 reçoit la créature.
        let now = world.now();
        world.kill_monster(wolf, 2, now);
        assert_eq!(taming_seen(&mut receivers[0]), (vec![(taming_mode::SUCCESS, 1, wolf)], vec!["TAMING_SUCCESS|Loup Bleu".to_string()]));
        let tamed: Vec<_> = std::iter::from_fn(|| rewards.try_recv().ok()).filter_map(|e| match e {
            WorldEvent::Tamed { card, creature, name } => Some((card, creature, name)),
            _ => None,
        }).collect();
        assert_eq!(tamed, vec![(41, 2901, "Loup Bleu".to_string())]);
        assert!(world.tamings.is_empty());

        // Chance nulle : échec, rien n'est donné.
        world.cast_cooldowns.clear();
        world.begin_spell(1, 1, wolf2, spell_quote(SpellKind::Taming, 0), tame(-1.0), vec![]).unwrap();
        let now = world.now();
        world.kill_monster(wolf2, 1, now);
        let (infos, texts) = taming_seen(&mut receivers[0]);
        assert_eq!((infos.last(), texts.last().map(String::as_str)), (Some(&(taming_mode::FAILED, 1, wolf2)), Some("TAMING_FAILED|Loup Bleu")));
        assert!(!std::iter::from_fn(|| rewards.try_recv().ok()).any(|e| matches!(e, WorldEvent::Tamed { .. })));

        // Le monstre abandonne (ou le dompteur part) : charme levé, mode 1.
        world.cast_cooldowns.clear();
        world.begin_spell(1, 1, wolf3, spell_quote(SpellKind::Taming, 0), tame(1.0), vec![]).unwrap();
        world.monsters.get_mut(&wolf3).unwrap().target = None;
        let now = world.now();
        world.tick_tamings(now);
        assert_eq!(taming_seen(&mut receivers[0]).0.last(), Some(&(taming_mode::CANCEL, 1, wolf3)));
        world.monsters.get_mut(&wolf3).unwrap().target = None;
        world.cast_cooldowns.clear();
        world.begin_spell(1, 1, wolf3, spell_quote(SpellKind::Taming, 0), tame(1.0), vec![]).unwrap();
        world.taming_card_gone(41);
        assert_eq!(taming_seen(&mut receivers[1]).0.last(), Some(&(taming_mode::CANCEL, 1, wolf3)));
        assert!(world.tamings.is_empty());
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
    }

    #[test]
    fn damage_spell_casts_fires_once_kills_and_recharges() {
        use rz_rappelz::spells::SpellKind;
        let (mut world, mut receivers) = test_world();
        let monster = test_monster(&mut world);
        world.update_visibility();
        let (events, mut rewards) = tokio::sync::mpsc::unbounded_channel();
        world.players.get_mut(&1).unwrap().events = events;
        let guid = world.players[&1].guid;
        let mp = world.players[&1].mp;
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        let q = spell_quote(SpellKind::Physical, 0);
        let known = vec![(2001u32, 1u8, 1000u32, 77u32)];
        world.begin_spell(1, guid, monster, q, crate::spells::Action::Effect, known.clone()).unwrap();
        assert_eq!(world.monsters[&monster].hp, 0, "attaque 16 contre 10 PV");
        assert_eq!(world.players[&1].mp, mp - 5);
        assert!(matches!(rewards.try_recv().unwrap(), WorldEvent::Reward { exp: 5, .. }));
        let packets: Vec<_> = std::iter::from_fn(|| receivers[0].try_recv().ok()).collect();
        let fire = packets.iter().filter(|p| p.id == game::ScSkill::ID).map(|p| game::ScSkill::from_packet(p).unwrap()).collect::<Vec<_>>();
        assert_eq!(fire.len(), 1);
        assert_eq!((fire[0].skill_type, fire[0].caster_mp, fire[0].mp_cost), (game::skill_type::FIRE, mp - 5, 5));
        // Queue FIRE : 9 octets puis l'impact de 32 octets (type, cible, PV finaux nuls).
        assert_eq!(fire[0].payload.len(), 9 + 32);
        assert_eq!(&fire[0].payload[10..14], &monster.to_le_bytes());
        assert_eq!(&fire[0].payload[14..18], &0i32.to_le_bytes());
        let list = packets.iter().find(|p| p.id == game::ScSkillList::ID).map(|p| game::ScSkillList::from_packet(p).unwrap()).unwrap();
        assert_eq!((list.skills[0].skill_id, list.skills[0].total_cool_time), (2001, 1000));
        assert!(list.skills[0].remain_cool_time > 900);
        // Recharge, puis cible morte.
        assert_eq!(world.begin_spell(1, guid, monster, q, crate::spells::Action::Effect, known), Err("Compétence en recharge."));
        world.cast_cooldowns.clear();
        assert_eq!(world.begin_spell(1, guid, monster, q, crate::spells::Action::Effect, vec![]), Err("Cible invalide ou hors de portée."));
        assert_eq!(world.players[&1].mp, mp - 5, "aucun coût sur un refus");
    }

    #[test]
    fn creature_casts_with_its_own_mp_cooldown_and_rewards_its_master() {
        use rz_rappelz::spells::SpellKind;
        let (mut world, mut receivers) = test_world();
        let pet = rz_database::pets::Pet { card: 5, entry: 1801, level: 10, exp: 0, name: "Yéti".into(), slot: 0 };
        let h = crate::summons::summon_handle(5);
        assert!(world.summon(1, &pet, 150.0, 24.0));
        let monster = test_monster(&mut world);
        world.update_visibility();
        let (events, mut rewards) = tokio::sync::mpsc::unbounded_channel();
        world.players.get_mut(&1).unwrap().events = events;
        let (guid, player_mp, mp) = (world.players[&1].guid, world.players[&1].mp, world.summons[&h].mp);
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        let q = spell_quote(SpellKind::Physical, 0);
        let known = vec![(2001u32, 1u8, 1000u32, 77u32)];
        world.begin_spell(h, h, monster, q, crate::spells::Action::Effect, known.clone()).unwrap();
        assert_eq!(world.monsters[&monster].hp, 0);
        assert_eq!((world.summons[&h].mp, world.players[&1].mp), (mp - 5, player_mp), "PM de la créature seulement");
        assert!(matches!(rewards.try_recv().unwrap(), WorldEvent::Reward { summon: Some(5), .. }), "récompense au maître");
        let packets: Vec<_> = std::iter::from_fn(|| receivers[0].try_recv().ok()).collect();
        let fire = packets.iter().filter(|p| p.id == game::ScSkill::ID).map(|p| game::ScSkill::from_packet(p).unwrap()).collect::<Vec<_>>();
        assert_eq!((fire.len(), fire[0].caster, fire[0].caster_mp), (1, h, mp - 5));
        let list = packets.iter().find(|p| p.id == game::ScSkillList::ID).map(|p| game::ScSkillList::from_packet(p).unwrap()).unwrap();
        assert_eq!((list.target, list.skills[0].skill_id, list.skills[0].total_cool_time), (h, 2001, 1000), "recharge sur la barre de la créature");
        assert!(list.skills[0].remain_cool_time >= 990, "reste = total : l'horloge part du FIRE");
        // Le FIRE arme l'horloge avec le reste déjà reçu ; un 403 après l'effacerait.
        let at = |id| packets.iter().position(|p| p.id == id).unwrap();
        assert!(at(game::ScSkillList::ID) < at(game::ScSkill::ID), "403 avant le FIRE");
        // Refus : CASTING en erreur avec la créature pour lanceur, au maître seul.
        let req = game::CsSkill { skill_id: 2001, skill_level: 1, caster: h, target: monster, x: 0.0, y: 0.0, z: 0.0, layer: 0 };
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        world.cast_refused(1, &req, crate::spells::casting_error::COOL_TIME);
        let refused = std::iter::from_fn(|| receivers[0].try_recv().ok()).find(|p| p.id == game::ScSkill::ID).map(|p| game::ScSkill::from_packet(&p).unwrap()).unwrap();
        assert_eq!((refused.caster, refused.skill_type, &refused.payload[4..6]), (h, game::skill_type::CASTING, &22u16.to_le_bytes()[..]));
        assert!(receivers[1].try_recv().is_err(), "rien pour l'observateur");
        // Codes à texte client : recharge 22, PM 21 ; les autres refus restent muets (code 6 + message).
        assert_eq!(crate::spells::casting_code(crate::spells::COOL_TIME_TEXT), Some(22));
        assert_eq!(crate::spells::casting_code(crate::spells::NOT_ENOUGH_MP_TEXT), Some(21));
        assert_eq!(crate::spells::casting_code("La créature est morte."), None);
        // Recharges séparées : la créature attend, son maître non.
        world.monsters.get_mut(&monster).unwrap().hp = 10;
        world.monsters.get_mut(&monster).unwrap().dead_since = None;
        assert_eq!(world.begin_spell(h, h, monster, q, crate::spells::Action::Effect, known), Err("Compétence en recharge."));
        assert!(world.begin_spell(1, guid, monster, q, crate::spells::Action::Effect, vec![]).is_ok());
        // Incantation : la créature ne suit plus son maître ; une attaque l'annule.
        world.cast_cooldowns.clear();
        world.monsters.get_mut(&monster).unwrap().hp = 10;
        world.monsters.get_mut(&monster).unwrap().dead_since = None;
        world.begin_spell(h, h, monster, spell_quote(SpellKind::Magical, 200), crate::spells::Action::Effect, vec![]).unwrap();
        let before = world.summons[&h].motion.position(world.now());
        world.players.get_mut(&1).unwrap().motion = Motion::at(400.0, 0.0);
        let now = world.now();
        world.tick_summons(now);
        assert_eq!(world.summons[&h].motion.position(now + 500), before, "pas de suivi pendant l'incantation");
        assert!(world.summon_attack(1, h, monster));
        world.tick_spells();
        assert!(!world.spells.contains_key(&h), "annulée par l'attaque");
        // Montée ou morte : plus de lancement.
        world.summons.get_mut(&h).unwrap().attack_target = None;
        world.summons.get_mut(&h).unwrap().hp = 0;
        assert_eq!(world.begin_spell(h, h, monster, q, crate::spells::Action::Effect, vec![]), Err("La créature est morte."));
    }

    #[test]
    fn creature_creation_fires_on_itself_without_impact_and_asks_its_master_for_the_items() {
        use rz_rappelz::spells::{Creation, SpellKind};
        let (mut world, mut receivers) = test_world();
        let pet = rz_database::pets::Pet { card: 5, entry: 1801, level: 10, exp: 0, name: "Yéti".into(), slot: 0 };
        let h = crate::summons::summon_handle(5);
        assert!(world.summon(1, &pet, 150.0, 24.0));
        let monster = test_monster(&mut world);
        world.update_visibility();
        let (events, mut created) = tokio::sync::mpsc::unbounded_channel();
        world.players.get_mut(&1).unwrap().events = events;
        let mp = world.summons[&h].mp;
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        let creation = Creation { products: [(691_205, 1), (0, 0), (0, 0)], cost: (0, 0) };
        let q = rz_rappelz::spells::SpellQuote { creation: Some(creation), self_only: true, ..spell_quote(SpellKind::CreateItem, 0) };
        // Cible : la créature elle-même (sans cible à choisir), jamais un monstre.
        assert_eq!(world.begin_spell(h, h, monster, q, crate::spells::Action::Effect, vec![]), Err("Cible invalide ou hors de portée."));
        world.begin_spell(h, h, h, q, crate::spells::Action::Effect, vec![(2001, 1, 1000, 77)]).unwrap();
        let events: Vec<_> = std::iter::from_fn(|| created.try_recv().ok()).collect();
        assert!(matches!(events.as_slice(), [WorldEvent::Created { skill: 2001, creation: c }] if *c == creation), "au maître, une fois");
        let fire = std::iter::from_fn(|| receivers[0].try_recv().ok())
            .filter(|p| p.id == game::ScSkill::ID).map(|p| game::ScSkill::from_packet(&p).unwrap()).collect::<Vec<_>>();
        assert_eq!((fire.len(), fire[0].skill_type, fire[0].caster, fire[0].caster_mp), (1, game::skill_type::FIRE, h, mp - 5));
        assert_eq!(fire[0].payload.len(), 9, "FIRE sans impact : seul le mouvement de fin");
        assert_eq!(world.monsters[&monster].target, None, "aucun monstre touché");
        // Recharge de la créature : un second essai est refusé, sans nouvel événement.
        assert_eq!(world.begin_spell(h, h, h, q, crate::spells::Action::Effect, vec![]), Err(crate::spells::COOL_TIME_TEXT));
        assert!(created.try_recv().is_err());
    }

    #[test]
    fn interrupted_cast_costs_nothing_and_heal_is_capped() {
        use rz_rappelz::spells::SpellKind;
        let (mut world, mut receivers) = test_world();
        let monster = test_monster(&mut world);
        world.update_visibility();
        let guid = world.players[&1].guid;
        let (mp, mhp) = (world.players[&1].mp, world.monsters[&monster].hp);
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        world.begin_spell(1, guid, monster, spell_quote(SpellKind::Magical, 200), crate::spells::Action::Effect, vec![]).unwrap();
        assert!(world.begin_spell(1, guid, monster, spell_quote(SpellKind::Magical, 200), crate::spells::Action::Effect, vec![]).is_err());
        world.tick_spells();
        assert_eq!(world.monsters[&monster].hp, mhp, "incantation en cours");
        world.cancel_restoration(1); // mouvement, annulation…
        let phases: Vec<u8> = std::iter::from_fn(|| receivers[0].try_recv().ok())
            .filter(|p| p.id == game::ScSkill::ID).map(|p| game::ScSkill::from_packet(&p).unwrap().skill_type).collect();
        assert_eq!(phases, vec![game::skill_type::CASTING, game::skill_type::CANCEL]);
        assert_eq!((world.players[&1].mp, world.monsters[&monster].hp), (mp, mhp));
        assert!(world.cast_cooldowns.is_empty());
        // Soin : plafonné aux PV max, montant réel dans l'impact ADD_HP.
        { let p = world.players.get_mut(&2).unwrap(); p.hp = p.max_hp - 3; }
        let max = world.players[&2].max_hp;
        let mut heal = spell_quote(SpellKind::Heal, 0);
        heal.flat = 500.0;
        world.begin_spell(1, guid, 2, heal, crate::spells::Action::Effect, vec![]).unwrap();
        assert_eq!(world.players[&2].hp, max);
        let fire = std::iter::from_fn(|| receivers[1].try_recv().ok()).filter(|p| p.id == game::ScSkill::ID)
            .map(|p| game::ScSkill::from_packet(&p).unwrap()).last().unwrap();
        assert_eq!(fire.payload.len(), 9 + 13);
        assert_eq!(fire.payload[9], game::skill_hit::ADD_HP);
        assert_eq!(&fire.payload[14..18], &max.to_le_bytes());
        assert_eq!(&fire.payload[18..22], &3i32.to_le_bytes());
        // Une compétence nuisible ne vise pas un joueur.
        world.cast_cooldowns.clear();
        assert!(world.begin_spell(1, guid, 2, spell_quote(SpellKind::Physical, 0), crate::spells::Action::Effect, vec![]).is_err());
    }

    #[test]
    fn curse_is_posed_changes_stats_pulses_kills_and_is_removed() {
        use rz_rappelz::spells::{SpellKind, StateQuote};
        use rz_rappelz::states::{Pulse, StateDef};
        let (mut world, mut receivers) = test_world();
        let monster = test_monster(&mut world);
        world.update_visibility();
        let (events, mut rewards) = tokio::sync::mpsc::unbounded_channel();
        world.players.get_mut(&1).unwrap().events = events;
        let guid = world.players[&1].guid;
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        let def = StateDef::fixture(5005, true, Some((Stat::Defence, -0.5)), Some((Pulse::MagicDamage, 100, 6.0)));
        let mut q = spell_quote(SpellKind::Curse, 0);
        // Probabilité nulle : RESULT d'échec, aucun état, mais le monstre est provoqué.
        q.state = Some(StateQuote { id: 5005, level: 2, duration: 300, chance: 0.0 });
        world.begin_spell(1, guid, monster, q, crate::spells::Action::State(def.clone()), vec![]).unwrap();
        assert!(world.mods(monster).is_neutral());
        assert_eq!(world.monsters[&monster].target, Some(1));
        world.cast_cooldowns.clear();
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        q.state = Some(StateQuote { id: 5005, level: 2, duration: 300, chance: 100.0 });
        world.begin_spell(1, guid, monster, q, crate::spells::Action::State(def.clone()), vec![]).unwrap();
        let packets: Vec<_> = std::iter::from_fn(|| receivers[0].try_recv().ok()).collect();
        let at = |id: u16| packets.iter().position(|p| p.id == id).unwrap();
        assert!(at(game::ScSkill::ID) < at(game::ScState::ID), "505 après FIRE");
        let fire = game::ScSkill::from_packet(&packets[at(game::ScSkill::ID)]).unwrap();
        assert_eq!(fire.payload.len(), 9 + 10);
        assert_eq!((fire.payload[9], fire.payload[14], fire.payload[15]), (game::skill_hit::RESULT, 1, 10));
        let state = game::ScState::from_packet(&packets[at(game::ScState::ID)]).unwrap();
        assert_eq!((state.handle, state.state_code, state.state_level), (monster, 5005, 2));
        assert_eq!(state.remain_time as u32 - state.start_time, 300);
        assert_eq!(world.stat(monster, Stat::Defence, 6), 3);
        // Un niveau plus faible est refusé ; un niveau égal garde la même instance.
        let weak = StateQuote { id: 5005, level: 1, duration: 900, chance: 100.0 };
        assert!(!world.apply_state(monster, 1, &weak, def.clone(), 0));
        assert!(world.apply_state(monster, 1, &q.state.unwrap(), def.clone(), 0));
        let again = std::iter::from_fn(|| receivers[0].try_recv().ok()).find(|p| p.id == game::ScState::ID).unwrap();
        assert_eq!(game::ScState::from_packet(&again).unwrap().state_handle, state.state_handle);
        assert_eq!(world.state_packets(monster).len(), 1);
        // Deux tics de 6 sur 10 PV : le second tue, récompense le lanceur et retire l'état.
        let start = world.now();
        world.tick_states(start + 50);
        assert_eq!(world.monsters[&monster].hp, 10);
        world.tick_states(start + 101);
        assert_eq!(world.monsters[&monster].hp, 4);
        world.tick_states(start + 101);
        assert_eq!(world.monsters[&monster].hp, 4, "un seul tic par intervalle");
        world.tick_states(start + 202);
        assert!(!world.monsters[&monster].alive());
        assert!(matches!(rewards.try_recv().unwrap(), WorldEvent::Reward { exp: 5, .. }));
        let packets: Vec<_> = std::iter::from_fn(|| receivers[0].try_recv().ok()).collect();
        let pulses: Vec<_> = packets.iter().filter(|p| p.id == game::ScStateDamage::ID).map(|p| game::ScStateDamage::from_packet(p).unwrap()).collect();
        assert_eq!(pulses.iter().map(|d| (d.caster, d.target, d.kind, d.value, d.result, d.last, d.total)).collect::<Vec<_>>(),
            vec![(1, monster, 1, 6, 4, false, 6), (1, monster, 1, 6, 0, true, 12)]);
        let gone = packets.iter().filter(|p| p.id == game::ScState::ID).map(|p| game::ScState::from_packet(p).unwrap()).last().unwrap();
        assert_eq!((gone.state_handle, gone.state_level), (state.state_handle, 0));
        assert!(world.state_packets(monster).is_empty());
        world.tick_states(start + 400);
    }

    #[test]
    fn bless_modifies_stats_heals_expires_and_falls_on_death() {
        use rz_rappelz::spells::{SpellKind, StateQuote};
        use rz_rappelz::states::{Pulse, StateDef};
        let (mut world, mut receivers) = test_world();
        let monster = test_monster(&mut world);
        world.update_visibility();
        let guid = world.players[&1].guid;
        let attack = StateDef::fixture(1001, false, Some((Stat::Attack, 0.5)), None);
        let mut q = spell_quote(SpellKind::Bless, 0);
        q.state = Some(StateQuote { id: 1001, level: 1, duration: 200, chance: 100.0 });
        assert!(world.begin_spell(1, guid, monster, q, crate::spells::Action::State(attack.clone()), vec![]).is_err());
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        world.begin_spell(1, guid, 2, q, crate::spells::Action::State(attack.clone()), vec![]).unwrap();
        assert_eq!((world.power_of(2, false), world.power_of(1, false)), (24, 16));
        let stats = std::iter::from_fn(|| receivers[1].try_recv().ok()).filter(|p| p.id == msg::ScStatInfo::ID)
            .filter_map(|p| msg::ScStatInfo::from_packet(&p).unwrap().combat_stats()).last().unwrap();
        assert_eq!(stats.attack, 24);
        // Vitesse d'attaque doublée : délai divisé par deux.
        let quick = StateDef::fixture(1002, false, Some((Stat::AttackSpeed, 1.0)), None);
        let long = StateQuote { id: 1002, level: 1, duration: 9000, chance: 100.0 };
        world.apply_state(2, 2, &long, quick.clone(), 0);
        assert_eq!((world.attack_delay(2, 150), world.attack_delay(1, 150)), (75, 150));
        // Soin périodique plafonné.
        let regen = StateDef::fixture(1003, false, None, Some((Pulse::HealHp, 100, 30.0)));
        world.players.get_mut(&2).unwrap().hp = 90;
        world.apply_state(2, 1, &StateQuote { id: 1003, level: 1, duration: 150, chance: 100.0 }, regen, 0);
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        let start = world.now();
        world.tick_states(start + 101);
        assert_eq!(world.players[&2].hp, 100);
        let heal = std::iter::from_fn(|| receivers[1].try_recv().ok()).find(|p| p.id == game::ScStateDamage::ID).map(|p| game::ScStateDamage::from_packet(&p).unwrap()).unwrap();
        assert_eq!((heal.kind, heal.value, heal.result, heal.last), (game::state_damage::HEAL_HP, 10, 100, true));
        // Expiration : 1001 et 1003 partent, 1002 reste ; la mort retire le reste.
        world.tick_states(start + 250);
        assert_eq!((world.power_of(2, false), world.state_packets(2).len()), (16, 1));
        world.players.get_mut(&2).unwrap().hp = 0;
        world.tick_states(start + 251);
        assert!(world.state_packets(2).is_empty());
        // Départ : aucun état ne survit.
        world.apply_state(1, 1, &long, quick, 0);
        world.remove_player(1);
        assert!(world.state_packets(1).is_empty());
    }

    #[test]
    fn area_spell_hits_near_monsters_several_times_and_respects_its_limit() {
        use rz_rappelz::spells::{Area, SpellKind, StateQuote};
        use rz_rappelz::states::StateDef;
        let (mut world, mut receivers) = test_world();
        let first = test_monster(&mut world);
        // Quatre autres monstres : deux dans la zone, un mort, un trop loin.
        let place = |world: &mut World, x: f32, hp: i32| {
            let m = test_monster(world);
            let e = world.monsters.get_mut(&m).unwrap();
            e.motion = Motion::at(x, 0.0);
            e.info.hp = hp;
            e.hp = hp;
            m
        };
        let near = place(&mut world, 30.0, 1000);
        let far_in = place(&mut world, 60.0, 1000);
        let dead = place(&mut world, 20.0, 1000);
        let out = place(&mut world, 75.0, 1000);
        let now = world.now();
        world.kill_monster(dead, 9, now);
        world.update_visibility();
        let guid = world.players[&1].guid;
        let mut q = spell_quote(SpellKind::Physical, 0);
        (q.area, q.hits) = (Some(Area { radius: 60.0, max_targets: 3 }), 2);
        q.state = Some(StateQuote { id: 9, level: 1, duration: 500, chance: 100.0 });
        let def = StateDef::fixture(9, true, Some((Stat::Defence, -0.5)), None);
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        world.begin_spell(1, guid, first, q, crate::spells::Action::State(def.clone()), vec![]).unwrap();
        assert!(!world.monsters[&first].alive());
        assert!(world.monsters[&near].hp < 1000 && world.monsters[&far_in].hp < 1000);
        assert_eq!(world.monsters[&out].hp, 1000);
        // Deux coups : PV finaux annoncés décroissants, dernier = PV réels.
        let fire = std::iter::from_fn(|| receivers[0].try_recv().ok()).filter(|p| p.id == game::ScSkill::ID)
            .map(|p| game::ScSkill::from_packet(&p).unwrap()).last().unwrap();
        assert_eq!(fire.payload.len(), 9 + 6 * 32);
        let impact = |n: usize| {
            let b = &fire.payload[9 + n * 32..];
            (u32::from_le_bytes(b[1..5].try_into().unwrap()), i32::from_le_bytes(b[5..9].try_into().unwrap()))
        };
        let of = |h: u32| (0..6).map(impact).filter(|i| i.0 == h).map(|i| i.1).collect::<Vec<_>>();
        assert_eq!(of(near).len(), 2);
        assert!(of(near)[0] > of(near)[1] && of(near)[1] == world.monsters[&near].hp);
        assert_eq!(of(far_in)[1], world.monsters[&far_in].hp);
        // Les survivants portent l'état et visent le lanceur ; le mort n'en porte pas.
        assert_eq!([first, near, far_in, out].map(|m| world.state_packets(m).len()), [0, 1, 1, 0]);
        assert_eq!([near, far_in, out].map(|m| world.monsters[&m].target), [Some(1), Some(1), None]);
        // Limite de cibles : la cible principale est toujours touchée.
        world.cast_cooldowns.clear();
        q.area = Some(Area { radius: 60.0, max_targets: 1 });
        let before = (world.monsters[&near].hp, world.monsters[&far_in].hp);
        world.begin_spell(1, guid, far_in, q, crate::spells::Action::State(def), vec![]).unwrap();
        assert!(world.monsters[&far_in].hp < before.1 && world.monsters[&near].hp == before.0);
    }

    #[test]
    fn controlled_monsters_neither_move_nor_attack_and_sleepers_wake() {
        use rz_rappelz::spells::StateQuote;
        use rz_rappelz::states::{Control, StateDef};
        let (mut world, mut receivers) = test_world();
        let monster = test_monster(&mut world);
        world.monsters.get_mut(&monster).unwrap().info.hp = 1000;
        world.monsters.get_mut(&monster).unwrap().hp = 1000;
        world.players.get_mut(&1).unwrap().motion = Motion::at(200.0, 0.0);
        world.update_visibility();
        let quote = |id| StateQuote { id, level: 1, duration: 10_000, chance: 100.0 };
        let mut root = StateDef::fixture(6007, true, None, None);
        root.control = Control { no_move: true, no_action: false, wakes: false };
        let mut sleep = StateDef::fixture(6005, true, None, None);
        sleep.control = Control { no_move: true, no_action: true, wakes: true };
        // Poursuite en cours, puis immobilisation : arrêt sur place annoncé, plus de poursuite.
        world.monsters.get_mut(&monster).unwrap().target = Some(1);
        world.tick_monsters(world.now() + 1);
        assert!(!world.monsters[&monster].motion.points.is_empty());
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        world.apply_state(monster, 1, &quote(6007), root, 0);
        assert!(world.monsters[&monster].motion.points.is_empty());
        assert!(std::iter::from_fn(|| receivers[0].try_recv().ok()).any(|p| p.id == msg::ScMove::ID));
        world.monsters.get_mut(&monster).unwrap().next_chase = 0;
        world.tick_monsters(world.now() + 200);
        assert!(world.monsters[&monster].motion.points.is_empty());
        // Immobilisé mais à portée : il attaque ; endormi : non.
        world.players.get_mut(&1).unwrap().motion = Motion::at(15.0, 0.0);
        let hp = world.players[&1].hp;
        world.tick_monsters(world.now() + 300);
        let hit = world.players[&1].hp;
        assert!(hit < hp);
        world.apply_state(monster, 1, &quote(6005), sleep, 0);
        world.tick_monsters(world.now() + 5000);
        assert_eq!(world.players[&1].hp, hit);
        // Un coup reçu réveille, sans lever l'immobilisation.
        assert_eq!(world.state_packets(monster).len(), 2);
        world.players.get_mut(&1).unwrap().attack_target = Some(monster);
        world.tick_player_attacks(world.now() + 5001);
        assert_eq!(world.control(monster), Control { no_move: true, no_action: false, wakes: false });
        world.tick_monsters(world.now() + 10_000);
        assert!(world.players[&1].hp < hit);
    }

    #[test]
    fn self_only_spell_refuses_another_target() {
        use rz_rappelz::spells::SpellKind;
        let (mut world, _receivers) = test_world();
        world.update_visibility();
        let guid = world.players[&1].guid;
        let mut q = spell_quote(SpellKind::Heal, 0);
        (q.self_only, q.range, q.flat) = (true, Some(0.0), 10.0);
        assert!(world.begin_spell(1, guid, 2, q, crate::spells::Action::Effect, vec![]).is_err());
        let hp = world.players[&1].hp;
        world.begin_spell(1, guid, 1, q, crate::spells::Action::Effect, vec![]).unwrap();
        assert!(world.players[&1].hp > hp);
    }

    /// Créature du joueur 1 (Yéti niveau 10, 280 PV max, carte 5), vue des deux joueurs.
    fn summoned(world: &mut World) -> u32 {
        let pet = rz_database::pets::Pet { card: 5, entry: 1801, level: 10, exp: 0, name: "Yéti".into(), slot: 0 };
        assert!(world.summon(1, &pet, 150.0, 24.0));
        world.update_visibility();
        crate::summons::summon_handle(5)
    }

    /// Soin ou bénédiction aux bénéficiaires donnés, sans part de l'attaque.
    fn ally_quote(kind: rz_rappelz::spells::SpellKind, reach: rz_rappelz::spells::Reach) -> rz_rappelz::spells::SpellQuote {
        let mut q = spell_quote(kind, 0);
        q.allies = q.allies.map(|a| rz_rappelz::spells::Allies { reach, ..a });
        q.ratio = 0.0;
        q
    }

    #[test]
    fn creature_heals_itself_and_its_master_with_shown_vitals() {
        use rz_rappelz::spells::{Reach, SpellKind};
        let (mut world, mut receivers) = test_world();
        let h = summoned(&mut world);
        world.summons.get_mut(&h).unwrap().hp = 10;
        let mut q = ally_quote(SpellKind::Heal, Reach::CasterAndMaster);
        (q.self_only, q.flat) = (true, 30.0);
        // Sans cible à choisir : la demande vise la créature elle-même.
        assert!(world.begin_spell(h, h, 1, q, crate::spells::Action::Effect, vec![]).is_err());
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        world.begin_spell(h, h, h, q, crate::spells::Action::Effect, vec![]).unwrap();
        assert_eq!((world.summons[&h].hp, world.players[&1].hp, world.players[&2].hp), (40, 80, 50));
        let packets: Vec<_> = std::iter::from_fn(|| receivers[0].try_recv().ok()).collect();
        let fire = packets.iter().filter(|p| p.id == game::ScSkill::ID).map(|p| game::ScSkill::from_packet(p).unwrap()).last().unwrap();
        // Deux ADD_HP de 13 octets, que le client ne joue pas à l'étape 401 : 509 avec le montant.
        assert_eq!((fire.target, fire.payload[5], fire.payload.len()), (h, 2, 9 + 2 * 13));
        assert_eq!((fire.payload[9], fire.payload[22]), (game::skill_hit::ADD_HP, game::skill_hit::ADD_HP));
        let shown: Vec<_> = packets.iter().filter(|p| p.id == game::ScHpMp::ID).map(|p| game::ScHpMp::from_packet(p).unwrap())
            .filter(|v| v.need_to_display).map(|v| (v.handle, v.add_hp, v.hp)).collect();
        assert_eq!(shown, vec![(h, 30, 40), (1, 30, 80)]);
    }

    #[test]
    fn zone_bless_reaches_own_side_then_the_party_and_stays_on_the_creature() {
        use rz_rappelz::spells::{Allies, Reach, SpellKind, StateQuote};
        use rz_rappelz::states::StateDef;
        let (mut world, mut receivers) = test_world();
        let h = summoned(&mut world);
        let def = StateDef::fixture(1001, false, Some((Stat::Attack, 0.5)), None);
        let mut q = ally_quote(SpellKind::Bless, Reach::Zone { radius: 120.0 });
        q.allies = q.allies.map(|a| Allies { others: false, ..a });
        (q.self_only, q.stage) = (true, 301);
        q.state = Some(StateQuote { id: 1001, level: 1, duration: 200, chance: 100.0 });
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        world.begin_spell(1, 1, 1, q, crate::spells::Action::State(def.clone()), vec![]).unwrap();
        // Hors groupe, le joueur 2 n'en profite pas ; la créature du lanceur, si.
        assert_eq!((world.state_packets(1).len(), world.state_packets(h).len(), world.state_packets(2).len()), (1, 1, 0));
        let fire = std::iter::from_fn(|| receivers[0].try_recv().ok()).filter(|p| p.id == game::ScSkill::ID)
            .map(|p| game::ScSkill::from_packet(&p).unwrap()).last().unwrap();
        assert_eq!((fire.payload[5], fire.payload.len()), (2, 9 + 2 * 10));
        assert_eq!((fire.payload[9], fire.payload[19]), (game::skill_hit::RESULT, game::skill_hit::RESULT));
        // En groupe : le joueur 2 aussi.
        let member = |guid: u32| crate::party::Member { guid, name: format!("Player{guid}"), level: 1, job: 0 };
        world.parties.create(member(1), "G").unwrap();
        world.parties.invite(1, 2, 0, 7).unwrap();
        world.parties.join(member(2), None, None, 0).unwrap();
        world.cast_cooldowns.clear();
        world.begin_spell(1, 1, 1, q, crate::spells::Action::State(def), vec![]).unwrap();
        assert_eq!(world.state_packets(2).len(), 1);
        // L'état de la créature : bonus d'attaque, renvoyé à son ENTER, gardé au tic, retiré au renvoi.
        assert!(world.power_of(h, false) > crate::gameplay::attack_for(10));
        assert!(world.summon_enter(h, world.now()).unwrap().iter().any(|p| p.id == game::ScState::ID));
        world.tick_states(world.now());
        assert_eq!(world.state_packets(h).len(), 1);
        assert!(world.unsummon(h));
        assert!(world.state_packets(h).is_empty());
    }

    #[test]
    fn player_heals_creatures_by_flags_and_the_master_card_follows() {
        use rz_rappelz::spells::{Allies, Reach, SpellKind};
        let (mut world, mut receivers) = test_world();
        let h = summoned(&mut world);
        world.summons.get_mut(&h).unwrap().hp = 10;
        let mut q = ally_quote(SpellKind::Heal, Reach::Target);
        q.allies = q.allies.map(|a| Allies { players: false, others: false, ..a });
        q.flat = 25.0;
        // Créatures seulement : ni soi-même, ni la créature d'un autre joueur hors groupe.
        assert!(world.begin_spell(1, 1, 1, q, crate::spells::Action::Effect, vec![]).is_err());
        assert!(world.begin_spell(2, 2, h, q, crate::spells::Action::Effect, vec![]).is_err());
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        world.begin_spell(1, 1, h, q, crate::spells::Action::Effect, vec![]).unwrap();
        assert_eq!(world.summons[&h].hp, 35);
        let packets: Vec<_> = std::iter::from_fn(|| receivers[0].try_recv().ok()).collect();
        let fire = packets.iter().filter(|p| p.id == game::ScSkill::ID).map(|p| game::ScSkill::from_packet(p).unwrap()).last().unwrap();
        assert_eq!((fire.target, fire.payload[9], fire.payload.len()), (h, game::skill_hit::ADD_HP, 9 + 13));
        // Impact joué (une cible à l'étape 401) : 509 sans nombre pour la fiche du maître.
        let card: Vec<_> = packets.iter().filter(|p| p.id == game::ScHpMp::ID).map(|p| game::ScHpMp::from_packet(p).unwrap())
            .map(|v| (v.handle, v.hp, v.need_to_display)).collect();
        assert_eq!(card, vec![(h, 35, false)]);
    }

    #[test]
    fn master_reach_aims_at_the_master_and_only_from_a_creature() {
        use rz_rappelz::spells::{Reach, SpellKind};
        let (mut world, mut receivers) = test_world();
        let h = summoned(&mut world);
        let mut q = ally_quote(SpellKind::Heal, Reach::Master);
        q.flat = 5.0;
        assert!(world.begin_spell(1, 1, 1, q, crate::spells::Action::Effect, vec![]).is_err(), "un joueur n'a pas de maître");
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        // Cible de la demande quelconque : le FIRE vise le maître.
        world.begin_spell(h, h, 2, q, crate::spells::Action::Effect, vec![]).unwrap();
        assert_eq!((world.players[&1].hp, world.players[&2].hp), (55, 50));
        let fire = std::iter::from_fn(|| receivers[0].try_recv().ok()).filter(|p| p.id == game::ScSkill::ID)
            .map(|p| game::ScSkill::from_packet(&p).unwrap()).last().unwrap();
        assert_eq!(fire.target, 1);
    }

    #[test]
    fn periodic_heal_on_a_creature_updates_its_card() {
        use rz_rappelz::spells::StateQuote;
        use rz_rappelz::states::{Pulse, StateDef};
        let (mut world, mut receivers) = test_world();
        let h = summoned(&mut world);
        world.summons.get_mut(&h).unwrap().hp = 10;
        let regen = StateDef::fixture(1003, false, None, Some((Pulse::HealHp, 100, 30.0)));
        assert!(world.apply_state(h, 1, &StateQuote { id: 1003, level: 1, duration: 150, chance: 100.0 }, regen, 0));
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        world.tick_states(world.now() + 101);
        assert!(world.summons[&h].hp > 10);
        let packets: Vec<_> = std::iter::from_fn(|| receivers[0].try_recv().ok()).collect();
        assert!(packets.iter().any(|p| p.id == game::ScStateDamage::ID));
        assert!(packets.iter().filter(|p| p.id == game::ScHpMp::ID).any(|p| game::ScHpMp::from_packet(p).unwrap().handle == h));
    }

    #[test]
    fn profile_raises_stats_and_vitals_and_survives_level_up() {
        use rz_rappelz::states::{Attributes, StateDef};
        let (mut world, mut receivers) = test_world();
        let monster = test_monster(&mut world);
        world.update_visibility();
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        let mut profile = crate::stats::Profile {
            attributes: Attributes { base: [20, 10, 10, 10, 10, 10, 10], ranged: false },
            ..Default::default()
        };
        profile.passives.push(Stat::Strength, 10.0, false);
        profile.passives.push(Stat::MaxHp, 0.5, true);
        world.set_profile(1, profile);
        // FOR +10 : 28 d'attaque ; PV max 100 → 150, PV courants inchangés.
        assert_eq!((world.power_of(1, false), world.players[&1].max_hp, world.players[&1].hp), (44, 150, 50));
        let packets: Vec<_> = std::iter::from_fn(|| receivers[0].try_recv().ok()).collect();
        assert!(packets.iter().any(|p| p.id == game::ScHpMp::ID && game::ScHpMp::from_packet(p).unwrap().max_hp == 150));
        let stat = packets.iter().filter(|p| p.id == msg::ScStatInfo::ID).map(|p| msg::ScStatInfo::from_packet(p).unwrap()).last().unwrap();
        assert_eq!(stat.combat_stats().unwrap().attack, 44);
        assert_eq!(i16::from_le_bytes([stat.stats[2], stat.stats[3]]), 30, "force affichée");
        // Même profil : rien n'est renvoyé.
        world.set_profile(1, profile);
        assert!(receivers[0].try_recv().is_err());
        // Un état s'ajoute aux passifs ; sa fin rend la valeur.
        let quote = rz_rappelz::spells::StateQuote { id: 9, level: 1, duration: 100, chance: 100.0 };
        world.apply_state(1, 1, &quote, StateDef::fixture(9, false, Some((Stat::MaxHp, 0.5)), None), 0);
        assert_eq!(world.players[&1].max_hp, 200);
        world.players.get_mut(&1).unwrap().hp = 190;
        let now = world.now();
        world.tick_states(now + 200);
        assert_eq!((world.players[&1].max_hp, world.players[&1].hp), (150, 150), "PV ramenés au nouveau maximum");
        // Montée de niveau : base du niveau 2 (120) et passifs conservés.
        world.set_player_level(1, 2, 1);
        assert_eq!((world.players[&1].max_hp, world.players[&1].hp, world.players[&1].base_max_hp), (180, 180, 120));
        // Le coup porté utilise l'attaque dérivée : au moins (48 − 3) × 0,9.
        world.monsters.get_mut(&monster).unwrap().hp = 1000;
        world.players.get_mut(&1).unwrap().attack_target = Some(monster);
        world.tick_player_attacks(now + 5000);
        assert!(1000 - world.monsters[&monster].hp >= 40);
    }

    #[test]
    fn toggle_switches_on_and_off_costs_mp_excludes_its_group_and_falls() {
        use rz_rappelz::spells::{SpellKind, StateQuote, ToggleQuote, PERMANENT};
        use rz_rappelz::states::StateDef;
        let (mut world, mut receivers) = test_world();
        world.update_visibility();
        let guid = world.players[&1].guid;
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        let toggle = |id: u32, state: u32| {
            let mut q = spell_quote(SpellKind::Toggle, 0);
            (q.id, q.group, q.self_only) = (id, id, true);
            q.state = Some(StateQuote { id: state, level: 1, duration: PERMANENT, chance: 100.0 });
            q.toggle = Some(ToggleQuote { upkeep: 4, group: 7 });
            q
        };
        let def = |id| StateDef::fixture(id, false, Some((Stat::Attack, 0.5)), None);
        let cast = |world: &mut World, q, state| world.begin_spell(1, guid, 1, q, crate::spells::Action::State(def(state)), vec![]);
        // Allumage : coût de lancement (5), FIRE avec RESULT muet, 505 permanent, 407 actif.
        cast(&mut world, toggle(3426, 13426), 13426).unwrap();
        assert_eq!((world.players[&1].mp, world.power_of(1, false)), (15, 24));
        let packets: Vec<_> = std::iter::from_fn(|| receivers[0].try_recv().ok()).collect();
        let fire = packets.iter().find(|p| p.id == game::ScSkill::ID).map(|p| game::ScSkill::from_packet(p).unwrap()).unwrap();
        assert_eq!((fire.payload.len(), fire.payload[9], fire.payload[15]), (9 + 10, game::skill_hit::RESULT, 0));
        let state = packets.iter().find(|p| p.id == game::ScState::ID).map(|p| game::ScState::from_packet(p).unwrap()).unwrap();
        assert_eq!((state.state_level, state.remain_time), (1, -1));
        let aura = |packets: &[RawPacket]| packets.iter().filter(|p| p.id == game::ScAura::ID)
            .map(|p| game::ScAura::from_packet(p).unwrap()).map(|a| (a.skill_id, a.active)).collect::<Vec<_>>();
        assert_eq!(aura(&packets), vec![(3426, true)]);
        assert!(std::iter::from_fn(|| receivers[1].try_recv().ok()).all(|p| p.id != game::ScAura::ID), "407 réservé au porteur");
        // Même groupe : la seconde remplace la première.
        cast(&mut world, toggle(3427, 13427), 13427).unwrap();
        assert_eq!((world.toggle_active(1, 3426), world.toggle_active(1, 3427), world.power_of(1, false)), (false, true, 24));
        // Entretien : 4 PM toutes les 5 s.
        let start = world.now();
        world.tick_states(start + 499);
        assert_eq!(world.players[&1].mp, 10);
        world.tick_states(start + 501);
        world.tick_states(start + 502);
        assert_eq!(world.players[&1].mp, 6);
        // Le joueur ne l'ôte pas par l'icône ; la même demande l'éteint, sans coût, malgré la recharge.
        world.dismiss_state(1, 13427);
        assert!(world.toggle_active(1, 3427));
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        cast(&mut world, toggle(3427, 13427), 13427).unwrap();
        assert_eq!((world.toggle_active(1, 3427), world.players[&1].mp, world.power_of(1, false)), (false, 6, 16));
        assert_eq!(aura(&std::iter::from_fn(|| receivers[0].try_recv().ok()).collect::<Vec<_>>()), vec![(3427, false)]);
        // PM insuffisants à l'entretien, puis mort : extinction.
        world.cast_cooldowns.clear();
        cast(&mut world, toggle(3426, 13426), 13426).unwrap();
        world.tick_states(world.now() + 600);
        assert!(!world.toggle_active(1, 3426));
        let mut own = StateDef::fixture(50, false, Some((Stat::Attack, 0.5)), None);
        own.removable = true;
        let quote = StateQuote { id: 50, level: 1, duration: 9000, chance: 100.0 };
        world.apply_state(1, 1, &quote, own, 0);
        world.dismiss_state(1, 50);
        assert!(world.state_packets(1).is_empty());
    }

    #[test]
    fn exclusive_states_replace_each_other() {
        use rz_rappelz::spells::StateQuote;
        use rz_rappelz::states::StateDef;
        let (mut world, _receivers) = test_world();
        let mut a = StateDef::fixture(1, false, Some((Stat::Attack, 0.5)), None);
        let mut b = StateDef::fixture(2, false, Some((Stat::Attack, 1.0)), None);
        (a.exclusive[0], b.exclusive[2]) = (7, 7);
        let quote = |id| StateQuote { id, level: 1, duration: 500, chance: 100.0 };
        world.apply_state(1, 1, &quote(1), a, 0);
        world.apply_state(1, 1, &quote(2), b, 0);
        assert_eq!((world.state_packets(1).len(), world.power_of(1, false)), (1, 32));
    }

    #[test]
    fn a_card_being_summoned_is_tracked_until_the_cast_ends() {
        let (mut world, mut receivers) = test_world();
        let guid = world.players[&1].guid;
        let pet = rz_database::pets::Pet { card: 5, entry: 1401, level: 1, ..Default::default() };
        let q = spell_quote(rz_rappelz::spells::SpellKind::Summon, 800);
        world.begin_spell(1, guid, 99, q, crate::spells::Action::Summon { pet, run_speed: 100.0, attack_range: 24.0 }, vec![]).unwrap();
        assert_eq!((world.summoning(5), world.summoning(6)), (Some(1), None));
        assert!(world.summons.is_empty());
        world.cancel_spell(1); // carte partie : sync_pets annule l'incantation
        assert_eq!(world.summoning(5), None);
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
    }

    #[test]
    fn summon_appears_follows_its_master_and_leaves_with_it() {
        let (mut world, mut receivers) = test_world();
        let pet = rz_database::pets::Pet { card: 5, entry: 1401, level: 3, exp: 0, name: "Pixie".into(), slot: 0 };
        let handle = crate::summons::summon_handle(5);
        assert!(world.summon(1, &pet, 150.0, 24.0));
        assert!(!world.summon(1, &pet, 150.0, 24.0), "déjà invoquée");
        let other = rz_database::pets::Pet { card: 6, ..pet.clone() };
        assert!(!world.summon(1, &other, 150.0, 24.0), "limite par joueur");
        // Un autre joueur voit l'ENTER avec le maître et le code de la créature.
        let seen = receivers.iter_mut().skip(1).any(|rx| std::iter::from_fn(|| rx.try_recv().ok())
            .filter(|p| p.id == msg::ScEnter::ID).filter_map(|p| msg::ScEnter::from_packet(&p).ok())
            .any(|e| e.handle == handle && matches!(&e.kind, EnterKind::Summon { master: 1, code: 1401, name, .. } if name == "Pixie")));
        assert!(seen, "ENTER d'invocation non reçu");
        assert!(world.can_see(2, handle, world.now()));
        // Suivi : le maître s'éloigne, la créature se met en route et s'arrête à distance.
        let (x, y) = world.player_position(1).unwrap();
        world.players.get_mut(&1).unwrap().motion = Motion::at(x + 150.0, y);
        let now = world.now();
        world.tick_summons(now);
        let s = &world.summons[&handle];
        assert!(!s.motion.points.is_empty());
        let end = s.motion.position(now + 10_000);
        assert!((dist(end, (x + 150.0, y)) - 20.0).abs() < 0.5, "{end:?}");
        // Téléportation : elle rejoint directement son maître, couche comprise.
        { let p = world.players.get_mut(&1).unwrap(); p.motion = Motion::at(x + 5000.0, y); p.layer = 4; }
        world.tick_summons(now + 100);
        let s = &world.summons[&handle];
        assert_eq!(s.layer, 4);
        assert!(dist(s.motion.position(now + 100), (x + 5000.0, y)) < 30.0);
        // Renvoi, puis départ du maître.
        assert!(world.unsummon(handle) && !world.unsummon(handle));
        assert!(world.summon(1, &pet, 150.0, 24.0));
        world.remove_player(1);
        assert!(world.summons.is_empty());
    }

    #[test]
    fn mount_links_rider_and_creature_until_dismount() {
        let (mut world, mut receivers) = test_world();
        let pet = rz_database::pets::Pet { card: 5, entry: 1001, level: 3, exp: 0, name: "Ornitho".into(), slot: 0 };
        let h = crate::summons::summon_handle(5);
        assert!(world.summon(1, &pet, 150.0, 24.0));
        world.update_visibility();
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        assert!(!world.mount(2, h, 200), "pas sa créature");
        assert!(world.mount(1, h, 200) && !world.mount(1, h, 200));
        assert_eq!((world.mount_of(1), world.riding_speed(1), world.players[&1].move_speed), (Some(h), Some(200), 200));
        // 320 au cavalier et à l'observateur, avec la position du cavalier.
        for rx in &mut receivers {
            let m = std::iter::from_fn(|| rx.try_recv().ok()).find(|p| p.id == game::ScMountSummon::ID)
                .map(|p| game::ScMountSummon::from_packet(&p).unwrap()).expect("320");
            assert_eq!((m.handle, m.summon_handle, m.x, m.y, m.success), (1, h, 0.0, 0.0, 1));
        }
        // La monture reste sous son cavalier et ne combat pas.
        world.players.get_mut(&1).unwrap().motion = Motion::at(300.0, 40.0);
        let now = world.now();
        world.tick_summons(now);
        assert_eq!(world.summons[&h].motion.position(now), (300.0, 40.0));
        let monster = test_monster(&mut world);
        assert!(!world.summon_attack(1, h, monster));
        // Un observateur qui les découvre reçoit les ENTER puis le lien, sans animation (success 0).
        world.players.get_mut(&2).unwrap().visible.clear();
        world.update_visibility();
        let ids: Vec<(u16, Option<game::ScMountSummon>)> = std::iter::from_fn(|| receivers[1].try_recv().ok())
            .map(|p| (p.id, (p.id == game::ScMountSummon::ID).then(|| game::ScMountSummon::from_packet(&p).unwrap()))).collect();
        let links: Vec<_> = ids.iter().filter_map(|(_, m)| m.clone()).collect();
        assert_eq!(links.len(), 1);
        assert_eq!((links[0].handle, links[0].summon_handle, links[0].success), (1, h, 0));
        let enters = ids.iter().filter(|(id, _)| *id == msg::ScEnter::ID).count();
        assert!(enters >= 2 && ids.iter().position(|(_, m)| m.is_some()) > ids.iter().position(|(id, _)| *id == msg::ScEnter::ID));
        // Renvoi : 321 avant 305, vitesse rendue.
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        assert!(world.unsummon(h));
        let ids: Vec<u16> = std::iter::from_fn(|| receivers[0].try_recv().ok()).map(|p| p.id).collect();
        let unmount = ids.iter().position(|&i| i == game::ScUnmountSummon::ID).expect("321");
        assert!(unmount < ids.iter().position(|&i| i == game::id::TS_SC_UNSUMMON).expect("305"));
        assert_eq!((world.mount_of(1), world.riding_speed(1), world.players[&1].move_speed), (None, None, 120));
        // Monture tuée : le cavalier tombe.
        assert!(world.summon(1, &pet, 150.0, 24.0));
        assert!(world.mount(1, h, 200));
        let now = world.now();
        world.hit_summon(monster, h, 1_000_000, 150, now);
        assert_eq!(world.summons[&h].hp, 0);
        assert_eq!(world.mount_of(1), None);
        assert!(!world.dismount(1));
        assert!(!world.mount(1, h, 200), "créature morte");
    }

    #[test]
    fn summon_fights_takes_hits_dies_and_obeys_client_moves() {
        let (mut world, mut receivers) = test_world();
        let monster = test_monster(&mut world);
        { let m = world.monsters.get_mut(&monster).unwrap(); m.info.hp = 400; m.hp = 400; m.info.attack = 2000; }
        let pet = rz_database::pets::Pet { card: 5, entry: 1801, level: 3, exp: 0, name: "Yéti".into(), slot: 0 };
        let h = crate::summons::summon_handle(5);
        assert!(world.summon(1, &pet, 150.0, 24.0));
        world.update_visibility();
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        // Seul le maître commande sa créature, et seulement contre un monstre vivant.
        assert!(!world.summon_attack(2, h, monster) && !world.summon_attack(1, h, 1));
        assert!(world.summon_attack(1, h, monster));
        assert_eq!(world.players[&1].attack_target, None, "le joueur ne part pas au combat");
        let now = world.now();
        world.tick_summons(now);
        let hp = world.monsters[&monster].hp;
        assert!(hp < 400);
        let event = std::iter::from_fn(|| receivers[0].try_recv().ok()).find(|p| p.id == game::ScAttackEvent::ID).unwrap();
        assert_eq!(game::ScAttackEvent::from_packet(&event).unwrap().attacker, h);
        // Le monstre riposte sur la créature ; le maître reçoit ses PV (fiche).
        assert_eq!(world.monsters[&monster].target, Some(h));
        world.tick_monsters(now + 1);
        let s = &world.summons[&h];
        assert!(s.hp == 0, "attaque 2000");
        let vitals = std::iter::from_fn(|| receivers[0].try_recv().ok()).filter(|p| p.id == game::ScHpMp::ID)
            .map(|p| game::ScHpMp::from_packet(&p).unwrap()).filter(|v| v.handle == h).last().unwrap();
        assert_eq!(vitals.hp, 0);
        assert_eq!(world.monsters[&monster].target, None, "la créature morte n'est plus une cible");
        // Morte : n'attaque plus, puis renvoyée.
        world.tick_summons(now + 200);
        assert_eq!(world.monsters[&monster].hp, hp);
        world.tick_summons(now + 600);
        assert!(world.summons.is_empty());
        // Déplacement envoyé par le client : la créature suit ses points et le serveur ne la conduit plus.
        assert!(world.summon(1, &pet, 150.0, 24.0));
        let (x, y) = world.summons[&h].motion.position(world.now());
        let req = msg::CsMoveRequest { handle: h, x, y, cur_time: 0, speed_sync: false, points: vec![MovePoint { x: x + 30.0, y }] };
        world.summon_move(2, req.clone());
        assert!(world.summons[&h].motion.points.is_empty(), "pas la créature de ce joueur");
        world.summon_move(1, req);
        assert_eq!(world.summons[&h].motion.points.len(), 1);
        world.players.get_mut(&1).unwrap().motion = Motion::at(x + 200.0, y);
        let later = world.now() + 1000;
        world.tick_summons(later);
        assert!(dist(world.summons[&h].motion.position(later + 100), (x + 30.0, y)) < 1.0, "aucun suivi imposé");
        world.summon_stop(1, h);
        // Le tueur avec une créature invoquée vivante : la récompense la désigne.
        let (events, mut rewards) = tokio::sync::mpsc::unbounded_channel();
        world.players.get_mut(&1).unwrap().events = events;
        let now = world.now();
        world.kill_monster(monster, 1, now);
        assert!(matches!(rewards.try_recv().unwrap(), WorldEvent::Reward { summon: Some(5), .. }));
    }

    #[test]
    fn potions_heal_up_to_the_maximum_and_cooldowns_are_reported_by_group() {
        let (mut world, mut receivers) = test_world();
        world.update_visibility();
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        // 50/100 PV, 20/50 PM : +900 PV plafonné à +50, +10 PM.
        assert_eq!(world.test_restore(1, 900, 10), (50, 10));
        let v = game::ScHpMp::from_packet(&receivers[1].try_recv().unwrap()).unwrap();
        assert_eq!((v.handle, v.hp, v.add_hp, v.mp, v.add_mp, v.need_to_display), (1, 100, 50, 30, 10, true));
        world.players.get_mut(&1).unwrap().hp = 0;
        assert_eq!(world.test_restore(1, 900, 10), (0, 0), "pas de soin pour un mort");
        // Recharge du groupe 1 : indice 0 de TS_SC_ITEM_COOL_TIME ; groupe propre : non affiché.
        world.test_item_cooldown(1, 1, 1000);
        world.test_item_cooldown(1, 0x8000_0000 | 602004, 1000);
        let cool = world.item_cool_times(1).cool_time;
        assert!(cool[0] > 900 && cool[1..].iter().all(|v| *v == 0));
        assert_eq!((world.item_cooldown(1, 1) > 0, world.item_cooldown(2, 1)), (true, 0));
    }

    #[test]
    fn a_killed_player_stays_dead_until_resurrected() {
        let (mut world, mut receivers) = test_world();
        let monster = test_monster(&mut world);
        world.monsters.get_mut(&monster).unwrap().info.attack = 5000;
        world.players.get_mut(&1).unwrap().motion = Motion::at(15.0, 0.0);
        world.update_visibility();
        let (events, mut rx) = tokio::sync::mpsc::unbounded_channel();
        world.players.get_mut(&1).unwrap().events = events;
        world.monsters.get_mut(&monster).unwrap().target = Some(1);
        let now = world.now();
        world.tick_monsters(now + 1);
        assert_eq!(world.players[&1].hp, 0);
        assert!(matches!(rx.try_recv().unwrap(), WorldEvent::Died));
        // Toujours mort : ni regen ni résurrection avant le délai, puis une seule demande.
        world.tick_dead(now + 5_000, 6_000);
        assert!(rx.try_recv().is_err() && world.players[&1].hp == 0);
        world.tick_dead(now + 6_002, 6_000);
        assert!(matches!(rx.try_recv().unwrap(), WorldEvent::AutoResurrect));
        world.tick_dead(now + 9_000, 6_000);
        assert!(rx.try_recv().is_err());
        // Sur place : 509 aux PV pleins, visible des autres ; un vivant n'est pas « ressuscité ».
        for r in &mut receivers { while r.try_recv().is_ok() {} }
        assert!(world.revive_here(1) && !world.revive_here(1));
        let v = game::ScHpMp::from_packet(&receivers[1].try_recv().unwrap()).unwrap();
        assert_eq!((v.handle, v.hp), (1, 100));
        assert_eq!(world.players[&1].dead_since, None);
    }

    #[test]
    fn ground_items_are_only_visible_on_their_own_layer() {
        let (mut world, mut receivers) = test_world();
        let (x, y) = world.player_position(1).unwrap();
        world.players.get_mut(&2).unwrap().layer = 3;
        let on_zero = world.drop_on_ground(500, 1, (x, y), 0, 0);
        let on_three = world.drop_on_ground(500, 1, (x, y), 3, 0);
        world.update_visibility();
        let sees = |w: &World, h: u32, item: u32| w.players[&h].visible.contains(&item);
        assert!(sees(&world, 1, on_zero) && !sees(&world, 1, on_three));
        assert!(sees(&world, 2, on_three) && !sees(&world, 2, on_zero));
        assert!(world.take_ground(1, on_three).is_none(), "autre couche");
        assert!(world.take_ground(1, on_zero).is_some());
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
    }

    #[test]
    fn loot_lands_near_the_corpse_owned_by_the_killer_then_expires() {
        let (mut world, mut receivers) = test_world();
        world.loot.creature.insert(42, vec![crate::loot::LootRow {item:602201,reference:0,chance:100.0,group:0,min:2,max:2}]);
        world.drop_monster_loot(0x2000_0001, 42, (0.0, 0.0), 1);
        assert_eq!(world.ground.items.len(), 1);
        let g = world.ground.items.values().next().unwrap().clone();
        assert_eq!((g.code, g.count, g.owner), (602201, 2, 1));
        assert!(g.handle > crate::ground::GROUND_HANDLE_BASE);
        assert!(!g.can_take(2, g.dropped_at) && g.can_take(1, g.dropped_at));
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        world.tick_ground(g.dropped_at + crate::ground::LIFETIME);
        assert!(world.ground.items.is_empty());
    }

    fn install_job_fixture(session:&mut crate::session::Session) {
        let fixed=|rows:Vec<Vec<u8>>| {let mut bytes=vec![0;132];bytes[128..132].copy_from_slice(&(rows.len() as u32).to_le_bytes());for row in rows {bytes.extend(row);}bytes};
        let basic=fixed(vec![[302i16,14,16,13,13,20,20,10].into_iter().flat_map(i16::to_le_bytes).collect()]);
        let exp=fixed((1..=49).map(|level|[i64::from(level),3,if level==2 {0}else{20},(1i64<<53)+1,i64::MAX].into_iter().flat_map(i64::to_le_bytes).collect()).collect());
        let summon=fixed(vec![[5i64,1068,21798].into_iter().flat_map(i64::to_le_bytes).collect()]);
        let data=&mut std::sync::Arc::get_mut(&mut session.ctx).unwrap().data;
        data.progression=Some(rz_rappelz::progression::ProgressionBook::from_rdb(&basic,&exp,&summon).unwrap());
        for depth in 0..4 {let id=100+depth;data.jobs.insert(id,crate::data::JobInfo{id,name:format!("Fixture{depth}"),job_class:0,job_depth:depth,stat_id:302});}
        let c=&mut session.in_game.as_mut().unwrap().character;c.set_extra("job",100);c.set_extra("jlv",1);c.set_extra("jp",20);c.set_extra("model0",17);
    }

    #[tokio::test]
    async fn job_quotes_keep_wide_costs_and_reject_unknown_corrupt_or_unsupported_rules() {
        use rz_proto::job::status;
        let (mut session,_)=isolated_session(None);install_job_fixture(&mut session);
        let get=|s:&crate::session::Session|crate::job_progression::preview(&s.ctx.data,1,&s.in_game.as_ref().unwrap().character);
        for (job,cost) in [(100,3),(101,20),(102,(1i64<<53)+1),(103,i64::MAX)] {
            let c=&mut session.in_game.as_mut().unwrap().character;c.set_extra("job",job);c.set_extra("jp",i64::MAX);
            let quote=get(&session);assert_eq!((quote.status,quote.cost),(status::READY,Some(cost)));assert_eq!(quote.base,Some((302,[14,16,13,13,20,20,10])));
        }
        let c=&mut session.in_game.as_mut().unwrap().character;c.set_extra("job",101);c.set_extra("jlv",2);
        assert_eq!(get(&session).status,status::MAXIMUM,"zero cost became a free level");
        let c=&mut session.in_game.as_mut().unwrap().character;c.set_extra("job",100);c.set_extra("jlv",49);
        assert_eq!(get(&session).status,status::READY);session.in_game.as_mut().unwrap().character.set_extra("jlv",50);
        assert_eq!(get(&session).status,status::MAXIMUM);
        for bad in ["0","-1","bad","9223372036854775807"] {session.in_game.as_mut().unwrap().character.set_extra("jlv",bad);assert_eq!(get(&session).status,status::INVALID_CHARACTER);}
        session.in_game.as_mut().unwrap().character.set_extra("jlv",1);
        for bad in ["-1","bad","9223372036854775808"] {session.in_game.as_mut().unwrap().character.set_extra("jp",bad);assert_eq!(get(&session).status,status::INVALID_CHARACTER);}
        let c=&mut session.in_game.as_mut().unwrap().character;c.set_extra("jp",2);c.set_extra("job",100);assert_eq!(get(&session).status,status::JP);
        session.in_game.as_mut().unwrap().character.set_extra("job",999);assert_eq!(get(&session).status,status::UNKNOWN_JOB);
        session.in_game.as_mut().unwrap().character.set_extra("job",100);
        for depth in [-1,4] {std::sync::Arc::get_mut(&mut session.ctx).unwrap().data.jobs.get_mut(&100).unwrap().job_depth=depth;assert_eq!(get(&session).status,status::UNSUPPORTED);}
        let d=&mut std::sync::Arc::get_mut(&mut session.ctx).unwrap().data;let job=d.jobs.get_mut(&100).unwrap();job.job_depth=0;job.stat_id=1234;
        assert_eq!(get(&session).status,status::UNSUPPORTED);assert_eq!(session.in_game.as_ref().unwrap().character.extra_i64("model0",0),17);
    }

    #[tokio::test]
    async fn job_requests_refuse_invalid_ownership_life_cast_funds_or_missing_profile_without_sql() {
        let (mut session,mut rx)=isolated_session(None);install_job_fixture(&mut session);session.ctx.chars.close().await;
        let before=session.in_game.as_ref().unwrap().character.extra.clone();
        for case in 0..6 {
            let mut request=rz_proto::job::CsJobLevelUp{target:1};
            match case {
                0=>request.target=2,
                1=>session.ctx.world.lock().unwrap().players.get_mut(&1).unwrap().hp=0,
                2=>session.in_game.as_mut().unwrap().character.set_extra("jp",0),
                3=>{std::sync::Arc::get_mut(&mut session.ctx).unwrap().data.progression=None;},
                4=>session.in_game.as_mut().unwrap().character.set_extra("job",999),
                _=>{let (d,r)=restoration_fixture();let mut w=session.ctx.world.lock().unwrap();let now=w.cast_clock();assert!(w.begin_restoration(1,&r,d.quote(1).unwrap(),vec![],now));},
            }
            // A closed pool would produce Err and detach if this refusal touched SQL.
            session.level_up_job(request).await.unwrap();assert!(session.in_game.is_some());assert!(session.ctx.world.lock().unwrap().players.contains_key(&1));
            let packets:Vec<_>=std::iter::from_fn(||rx.try_recv().ok()).collect();
            let result=packets.iter().find(|p|p.id==msg::ScResult::ID).map(|p|msg::ScResult::from_packet(p).unwrap()).unwrap();
            assert_eq!(result.request,rz_proto::job::CS_JOB_LEVEL_UP);assert_ne!(result.result,0);
            assert!(packets.iter().all(|p|p.id!=game::ScExpUpdate::ID && p.id!=game::ScLevelUpdate::ID));
            session.ctx.world.lock().unwrap().players.get_mut(&1).unwrap().hp=50;
            session.in_game.as_mut().unwrap().character.extra=before.clone();
            if case==3 {install_job_fixture(&mut session);}
        }
        assert_eq!(session.in_game.as_ref().unwrap().character.extra,before);
    }

    #[tokio::test]
    async fn job_previews_require_opt_in_and_remain_private_even_when_catalog_is_unavailable() {
        let (mut session,mut rx)=isolated_session(None);install_job_fixture(&mut session);
        session.send_job_progress();assert!(rx.try_recv().is_err());
        session.enable_skills(rz_proto::skills::VERSION);
        let packets:Vec<_>=std::iter::from_fn(||rx.try_recv().ok()).collect();
        let preview=rz_proto::job::ScJobProgress::from_packet(packets.iter().find(|p|p.id==rz_proto::job::SC_JOB_PROGRESS).unwrap()).unwrap();
        assert_eq!((preview.target,preview.job,preview.job_level,preview.jp,preview.cost,preview.status),(1,100,1,20,Some(3),rz_proto::job::status::READY));
        std::sync::Arc::get_mut(&mut session.ctx).unwrap().data.progression=None;
        session.send_job_progress();assert!(rx.try_recv().is_err(),"profile-absent legacy traffic changed");
    }

    #[tokio::test]
    async fn failed_job_commit_detaches_without_publishing_a_gain_or_stale_cleanup_save() {
        let (mut session,mut rx)=isolated_session(None);install_job_fixture(&mut session);
        session.enable_skills(rz_proto::skills::VERSION);while rx.try_recv().is_ok(){}
        session.ctx.chars.close().await;
        let result=session.level_up_job(rz_proto::job::CsJobLevelUp{target:1}).await;
        assert!(result.is_err());assert!(session.in_game.is_none()&&session.skill_catalog.is_none()&&session.events_rx.is_none());
        assert!(!session.ctx.world.lock().unwrap().players.contains_key(&1));
        assert!(rx.try_recv().is_err(),"failed COMMIT announced a job level or wallet change");
        session.leave_world().await.unwrap();
    }

    #[test]
    fn job_level_publication_changes_no_vitals_and_rechecks_current_observer_visibility() {
        let (mut world,mut receivers)=test_world();world.players.get_mut(&1).unwrap().enter.creature.level=1;
        let (mut extra,_)=test_world();let mut hidden=extra.players.remove(&1).unwrap();let (tx,mut hidden_rx)=tokio::sync::mpsc::unbounded_channel();hidden.handle=3;hidden.guid=3;hidden.layer=1;hidden.tx=tx;world.add_player(hidden);
        while hidden_rx.try_recv().is_ok() {} // FLIST / DLIST de l'entrée en jeu
        let p=&world.players[&1];let before=(p.hp,p.mp,p.max_hp,p.max_mp,p.attack,p.defence,p.enter.creature.level);
        world.publish_job_level(1,1,2);
        for rx in &mut receivers {let update=game::ScLevelUpdate::from_packet(&rx.try_recv().unwrap()).unwrap();assert_eq!((update.handle,update.level,update.job_level),(1,1,2));assert!(rx.try_recv().is_err());}
        assert!(hidden_rx.try_recv().is_err());let p=&world.players[&1];assert_eq!((p.hp,p.mp,p.max_hp,p.max_mp,p.attack,p.defence,p.enter.creature.level),before);
        world.players.get_mut(&2).unwrap().motion=Motion::at(900.,0.);world.publish_job_level(1,1,3);
        assert!(receivers[1].try_recv().is_err(),"stale visibility leaked job-level update");
    }

    #[tokio::test]
    async fn stale_replaced_session_cannot_save_its_snapshot_or_remove_the_new_owner() {
        for lobby in [false,true] {
            let (mut session,mut rx)=isolated_session(None);session.ctx.chars.close().await;
            {let mut w=session.ctx.world.lock().unwrap();let p=w.players.get_mut(&1).unwrap();p.guid=999;p.account_id=999;}
            assert!(session.character_snapshot().is_none());
            let result=if lobby {session.leave_world().await}else{session.save().await};
            assert!(result.unwrap_err().to_string().contains("world ownership lost"),"stale save reached SQL");
            assert!(session.in_game.is_none());assert_eq!(session.ctx.world.lock().unwrap().players[&1].guid,999);assert!(rx.try_recv().is_err());
            session.leave_world().await.unwrap();
        }
    }

    #[tokio::test]
    async fn stale_queued_reward_cannot_overwrite_a_reauthenticated_character() {
        let (mut session,mut rx)=isolated_session(None);session.ctx.chars.close().await;
        {let mut w=session.ctx.world.lock().unwrap();let mut player=w.remove_player(1).unwrap();player.handle=3;w.add_player(player);}
        while rx.try_recv().is_ok() {} // FLIST / DLIST de l'entrée en jeu
        let result=session.handle_world_event(WorldEvent::Reward{exp:5,jp:3,gold:10,monster:"Fixture".into(),monster_id:0,summon:None}).await;
        assert!(result.unwrap_err().to_string().contains("reward lost world ownership"));assert!(session.in_game.is_none());
        assert_eq!(session.ctx.world.lock().unwrap().players[&3].guid,1);assert!(rx.try_recv().is_err());session.leave_world().await.unwrap();
    }

    #[tokio::test]
    async fn failed_learning_commit_keeps_jp_skills_and_session_snapshot_unchanged() {
        use rz_rappelz::skills::{SkillBook,SkillDefinition,LearningRule};
        let book=SkillBook::from_parts(vec![SkillDefinition {id:42,valid:true,passive:false,learning_jp:[3;50]}],
            vec![LearningRule {tree:10,skill:42,group:0,min:1,max:3,player_level:1,job_level:1,ratio:1.0,prerequisites:[(0,0);3],enhance_min:0,enhance_max:5}],vec![(100,10)]);
        let (mut session,mut rx)=isolated_session(Some(book));
        let c=&mut session.in_game.as_mut().unwrap().character;c.set_extra("job",100);c.set_extra("jlv",1);c.set_extra("jp",10);
        let before=c.clone();
        session.learn_skill(game::CsLearnSkill {target:1,skill_id:42,base_random_skill_id:0,skill_level:1}).await.unwrap();
        let after=&session.in_game.as_ref().unwrap().character;
        assert_eq!(after.extra,before.extra);assert_eq!(after.health,before.health);assert_eq!(after.power1,before.power1);
        let packets:Vec<_>=std::iter::from_fn(||rx.try_recv().ok()).collect();
        assert_eq!(packets.len(),2);assert!(packets.iter().all(|p|p.id!=game::ScSkillList::ID && p.id!=game::ScExpUpdate::ID));
        let result=msg::ScResult::from_packet(&packets[0]).unwrap();assert_eq!(result.request,game::id::TS_CS_LEARN_SKILL);assert_ne!(result.result,0);
        assert!(msg::ScChat::from_packet(&packets[1]).unwrap().message.contains("aucun JP débité"));
    }

    #[tokio::test]
    async fn failed_reward_commit_publishes_no_gain_and_cannot_save_an_old_snapshot_at_disconnect() {
        let (mut session,mut rx)=isolated_session(None);
        session.ctx.chars.close().await;
        let result=session.handle_world_event(WorldEvent::Reward {exp:500,jp:3,gold:20,monster:"Fixture".into(),monster_id:0,summon:None}).await;
        assert!(result.is_err());assert!(session.in_game.is_none());assert!(session.events_rx.is_none());
        assert!(!session.ctx.world.lock().unwrap().players.contains_key(&1));
        let packets:Vec<_>=std::iter::from_fn(||rx.try_recv().ok()).collect();
        assert!(packets.iter().all(|p| p.id!=game::ScExpUpdate::ID && p.id!=game::ScGoldUpdate::ID));
        assert!(packets.iter().all(|p| p.id!=msg::ScChat::ID));
        // The pool is closed: a successful leave proves cleanup issues no stale SQL save.
        session.leave_world().await.unwrap();
    }

    #[tokio::test]
    async fn failed_periodic_or_lobby_save_detaches_player_and_releases_the_socket_sender() {
        for lobby in [false,true] {
            let (mut session,mut rx)=isolated_session(None);
            session.ctx.chars.close().await;
            let result=if lobby {session.leave_world().await} else {session.save().await};
            assert!(result.is_err());assert!(session.in_game.is_none(),"failed save retained a phantom session");
            assert!(!session.ctx.world.lock().unwrap().players.contains_key(&1));
            session.leave_world().await.unwrap();
            drop(session);
            while rx.try_recv().is_ok() {}
            assert!(matches!(rx.try_recv(),Err(tokio::sync::mpsc::error::TryRecvError::Disconnected)));
        }
    }

    #[test]
    fn query_and_new_visibility_read_current_vitals_after_combat_or_regeneration() {
        let (mut world, mut receivers) = test_world();
        let player = world.players.get_mut(&1).unwrap();
        player.enter.creature.hp = 100;
        player.enter.creature.mp = 50;
        player.hp = 43;
        player.mp = 12;
        world.query(2, 1);
        let enter = msg::ScEnter::from_packet(&receivers[1].try_recv().unwrap()).unwrap();
        let EnterKind::Player(player) = enter.kind else { panic!("expected player") };
        assert_eq!((player.creature.hp, player.creature.max_hp, player.creature.mp, player.creature.max_mp), (43, 100, 12, 50));
        while receivers[1].try_recv().is_ok() {}
        let player = world.players.get_mut(&1).unwrap();
        player.hp = 48;
        player.mp = 15;
        world.players.get_mut(&2).unwrap().visible.clear();
        world.update_visibility();
        let enter = msg::ScEnter::from_packet(&receivers[1].try_recv().unwrap()).unwrap();
        let EnterKind::Player(player) = enter.kind else { panic!("expected player") };
        assert_eq!((player.creature.hp, player.creature.mp), (48, 15));
    }

    #[test]
    fn motion_interpolation() {
        let m = Motion {
            x: 0.0,
            y: 0.0,
            start_time: 100,
            points: vec![MovePoint { x: 100.0, y: 0.0 }, MovePoint { x: 100.0, y: 100.0 }],
            speed: 100.0,
        };
        assert_eq!(m.position(100), (0.0, 0.0));
        assert_eq!(m.position(150), (50.0, 0.0));
        assert_eq!(m.position(250), (100.0, 50.0));
        assert_eq!(m.position(10_000), (100.0, 100.0));
    }

    fn test_monster(world: &mut World) -> u32 {
        world.spawn_monster(MonsterInfo {
            id: 711, name: "Fixture".into(), level: 1, hp: 10, mp: 5,
            attack: 20, defence: 6, magic_defence: 4, exp: 5, jp: 3, gold_min: 0, gold_max: 0,
            run_speed: 100.0, attack_range: 20.0, race: 0, taming_id: 0, taming_chance: 0.0,
        }, 10.0, 0.0, 0.0, 15)
    }

    #[test]
    fn queries_reject_stale_range_layer_and_expired_corpse_visibility() {
        let (mut world, mut receivers) = test_world();
        let monster = test_monster(&mut world);
        world.update_visibility();
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        // Cached visibility has not yet caught up with these live changes.
        world.players.get_mut(&1).unwrap().motion = Motion::at(1000.0, 0.0);
        world.query(2, 1);
        assert!(receivers[1].try_recv().is_err(), "out-of-range player disclosed");
        world.players.get_mut(&1).unwrap().motion = Motion::at(0.0, 0.0);
        world.players.get_mut(&1).unwrap().layer = 1;
        world.query(2, 1);
        assert!(receivers[1].try_recv().is_err(), "other-layer player disclosed");
        world.started = Instant::now() - std::time::Duration::from_secs(4);
        world.monsters.get_mut(&monster).unwrap().dead_since = Some(0);
        world.monsters.get_mut(&monster).unwrap().hp = 0;
        world.query(2, monster);
        assert!(receivers[1].try_recv().is_err(), "expired corpse reintroduced");
        world.monsters.get_mut(&monster).unwrap().dead_since = Some(world.now());
        world.query(2, monster);
        assert!(receivers[1].try_recv().is_ok(), "recent visible corpse should be queryable");
        while receivers[1].try_recv().is_ok() {}
        world.players.get_mut(&2).unwrap().visible.remove(&monster);
        world.query(2, monster);
        assert!(receivers[1].try_recv().is_err(), "unannounced object disclosed");
    }

    #[test]
    fn combat_rechecks_live_visibility_and_stops_across_layers() {
        let (mut world, _) = test_world();
        let monster = test_monster(&mut world);
        world.update_visibility();
        assert!(world.start_attack(1, monster));
        world.players.get_mut(&1).unwrap().layer = 1;
        world.tick_player_attacks(1);
        assert_eq!(world.monsters[&monster].hp, 10, "attack crossed layers");
        assert_eq!(world.players[&1].attack_target, None);
        assert!(!world.start_attack(1, monster));
        world.monsters.get_mut(&monster).unwrap().target = Some(1);
        world.tick_monsters(1);
        assert_eq!(world.players[&1].hp, 50, "retaliation crossed layers");
        assert_eq!(world.monsters[&monster].target, None);
        world.players.get_mut(&1).unwrap().layer = 0;
        world.players.get_mut(&1).unwrap().hp = 0;
        assert!(!world.start_attack(1, monster), "dead player armed an attack");
        world.players.get_mut(&1).unwrap().hp = 50;
        world.players.get_mut(&1).unwrap().motion = Motion::at(1000.0, 0.0);
        assert!(!world.start_attack(1, monster), "hidden monster targeted");
    }

    #[test]
    fn corpse_leave_respawn_and_second_kill_award_once_each() {
        let (mut world, mut receivers) = test_world();
        let monster = test_monster(&mut world);
        let (events, mut rewards) = tokio::sync::mpsc::unbounded_channel();
        world.players.get_mut(&1).unwrap().events = events;
        world.update_visibility();
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        assert!(world.start_attack(1, monster));
        world.tick_player_attacks(0);
        assert_eq!(world.monsters[&monster].hp, 0);
        assert!(matches!(rewards.try_recv().unwrap(), WorldEvent::Reward { exp: 5, jp: 3, .. }));
        world.tick_player_attacks(150);
        assert!(rewards.try_recv().is_err());
        world.started = Instant::now() - std::time::Duration::from_secs(4);
        world.update_visibility();
        for rx in &mut receivers {
            let packets: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
            assert!(packets.iter().any(|p| p.id == msg::ScLeave::ID
                && msg::ScLeave::from_packet(p).unwrap().handle == monster));
        }
        world.tick_monsters(1499);
        assert!(!world.monsters[&monster].alive());
        world.tick_monsters(1500);
        world.started = Instant::now() - std::time::Duration::from_secs(15);
        world.update_visibility();
        for rx in &mut receivers {
            let enter = msg::ScEnter::from_packet(&rx.try_recv().unwrap()).unwrap();
            assert_eq!(enter.handle, monster);
            let EnterKind::Monster { creature, .. } = enter.kind else { panic!("expected monster") };
            assert_eq!((creature.hp, creature.mp), (10, 5));
        }
        assert!(world.start_attack(1, monster));
        world.tick_player_attacks(1500);
        assert!(matches!(rewards.try_recv().unwrap(), WorldEvent::Reward { exp: 5, jp: 3, .. }));
        assert!(rewards.try_recv().is_err());
    }

    #[test]
    fn revival_refreshes_nearby_observers_and_clears_combat() {
        let (mut world, mut receivers) = test_world();
        let monster = test_monster(&mut world);
        world.monsters.get_mut(&monster).unwrap().target = Some(1);
        world.update_visibility();
        for rx in &mut receivers { while rx.try_recv().is_ok() {} }
        let player = world.players.get_mut(&1).unwrap();
        player.hp = 0;
        player.mp = 1;
        player.attack_target = Some(monster);
        world.revive(1, 120.0, 30.0);
        assert_eq!(world.players[&1].attack_target, None);
        let own: Vec<_> = std::iter::from_fn(|| receivers[0].try_recv().ok()).collect();
        assert_eq!(own[0].id, game::ScHpMp::ID);
        let warp = msg::ScWarp::from_packet(&own[1]).unwrap();
        assert_eq!((warp.x, warp.y), (120.0, 30.0));
        let packets: Vec<_> = std::iter::from_fn(|| receivers[1].try_recv().ok()).collect();
        let enter = packets.iter().find(|p| p.id == msg::ScEnter::ID).expect("observer did not receive the revived position");
        let enter = msg::ScEnter::from_packet(enter).unwrap();
        assert_eq!((enter.handle, enter.x, enter.y), (1, 120.0, 30.0));
        let EnterKind::Player(player) = enter.kind else { panic!("expected player") };
        assert_eq!((player.creature.hp, player.creature.mp), (100, 50));
        assert!(!packets.iter().any(|p| p.id == msg::ScLeave::ID), "nearby target should remain selected");
        assert_eq!(world.monsters[&monster].target, None, "revived player retained an aggressor");
    }

    #[test]
    fn teleport_sends_leave_and_enter_to_the_correct_observers_immediately() {
        let (mut world, mut receivers) = test_world();
        let (mut other_world, mut other_receivers) = test_world();
        let mut newcomer = other_world.players.remove(&2).unwrap();
        newcomer.handle = 3;
        newcomer.motion = Motion::at(1000.0, 0.0);
        newcomer.visible.clear();
        world.add_player(newcomer);
        world.update_visibility();
        for rx in receivers.iter_mut().chain(other_receivers.iter_mut()) { while rx.try_recv().is_ok() {} }
        world.teleport(1, 1000.0, 0.0, 0.0);
        let former: Vec<_> = std::iter::from_fn(|| receivers[1].try_recv().ok()).collect();
        assert!(former.iter().any(|p| p.id == msg::ScLeave::ID
            && msg::ScLeave::from_packet(p).unwrap().handle == 1), "old observer retained teleported player");
        assert!(!former.iter().any(|p| p.id == msg::ScEnter::ID));
        let entered: Vec<_> = std::iter::from_fn(|| other_receivers[1].try_recv().ok()).collect();
        assert_eq!(entered.iter().filter(|p| p.id == msg::ScEnter::ID).count(), 1);
        let enter = msg::ScEnter::from_packet(entered.iter().find(|p| p.id == msg::ScEnter::ID).unwrap()).unwrap();
        assert_eq!((enter.handle, enter.x), (1, 1000.0));
    }

    #[test]
    fn moving_player_query_and_new_visibility_resume_only_the_unfinished_route() {
        let (mut world, mut receivers) = test_world();
        world.players.get_mut(&1).unwrap().motion = Motion {
            x: 0.0, y: 0.0, start_time: 0, speed: 100.0,
            points: vec![MovePoint { x: 100.0, y: 0.0 }, MovePoint { x: 300.0, y: 0.0 }],
        };
        world.started = Instant::now() - std::time::Duration::from_millis(1500);
        world.query(2, 1);
        let packets: Vec<_> = std::iter::from_fn(|| receivers[1].try_recv().ok()).collect();
        let entered = msg::ScEnter::from_packet(&packets[0]).unwrap();
        assert!(entered.x >= 100.0 && entered.x < 300.0);
        let movement = packets.iter().find(|p| p.id == msg::ScMove::ID).expect("moving player ENTER omitted remaining motion");
        let movement = msg::ScMove::from_packet(movement).unwrap();
        assert_eq!(movement.points, [MovePoint { x: 300.0, y: 0.0 }]);
        assert_eq!(movement.speed, 100);
        assert!(movement.start_time >= 150);
        world.players.get_mut(&2).unwrap().visible.clear();
        world.update_visibility();
        let packets: Vec<_> = std::iter::from_fn(|| receivers[1].try_recv().ok()).collect();
        assert!(packets.iter().any(|p| p.id == msg::ScMove::ID), "late observer did not resume movement");
        world.started = Instant::now() - std::time::Duration::from_secs(4);
        world.query(2, 1);
        let packets: Vec<_> = std::iter::from_fn(|| receivers[1].try_recv().ok()).collect();
        assert!(!packets.iter().any(|p| p.id == msg::ScMove::ID), "completed route was replayed");
    }

    #[test]
    fn moving_monster_snapshot_does_not_replay_reached_or_zero_length_points() {
        let (mut world, _) = test_world();
        let handle = test_monster(&mut world);
        world.monsters.get_mut(&handle).unwrap().motion = Motion {
            x: 0.0, y: 0.0, start_time: 100, speed: 100.0,
            points: vec![MovePoint { x: 0.0, y: 0.0 }, MovePoint { x: 100.0, y: 0.0 }, MovePoint { x: 300.0, y: 0.0 }],
        };
        let packets = world.enter_packets(handle, 200);
        let movement = msg::ScMove::from_packet(packets.iter().find(|p| p.id == msg::ScMove::ID).unwrap()).unwrap();
        assert_eq!(movement.points, [MovePoint { x: 300.0, y: 0.0 }]);
        assert_eq!(movement.start_time, 200);
        assert_eq!(world.enter_packets(handle, 500).len(), 1, "finished monster motion replayed");
        world.monsters.get_mut(&handle).unwrap().motion.speed = 0.0;
        assert_eq!(world.enter_packets(handle, 100).len(), 1, "stationary monster emitted motion");
    }

    #[test]
    fn layer_change_publishes_warp_visibility_and_clears_combat_before_return() {
        let (mut world,mut receivers)=test_world();let monster=test_monster(&mut world);
        world.update_visibility();
        for rx in &mut receivers {while rx.try_recv().is_ok(){}}
        world.players.get_mut(&1).unwrap().attack_target=Some(monster);
        world.monsters.get_mut(&monster).unwrap().target=Some(1);
        assert!(world.change_layer(1,1));
        assert_eq!(world.players[&1].layer,1);
        assert!(world.players[&1].visible.is_empty());
        assert_eq!(world.players[&1].attack_target,None);
        assert_eq!(world.monsters[&monster].target,None);
        let own:Vec<_>=std::iter::from_fn(||receivers[0].try_recv().ok()).collect();
        let warp=msg::ScWarp::from_packet(&own[0]).unwrap();assert_eq!(warp.layer,1);
        let packets:Vec<_>=std::iter::from_fn(||receivers[1].try_recv().ok()).collect();
        assert!(packets.iter().any(|p|p.id==msg::ScLeave::ID && msg::ScLeave::from_packet(p).unwrap().handle==1));
        assert!(!world.can_see(2,1,world.now()));assert!(!world.can_see(1,2,world.now()));
        assert!(!world.start_attack(1,monster));
        while receivers[0].try_recv().is_ok(){}
        assert!(world.change_layer(1,0));
        let packets:Vec<_>=std::iter::from_fn(||receivers[1].try_recv().ok()).collect();
        let enter=msg::ScEnter::from_packet(packets.iter().find(|p|p.id==msg::ScEnter::ID).unwrap()).unwrap();
        assert_eq!((enter.handle,enter.layer),(1,0));
        while receivers[0].try_recv().is_ok(){}
        assert!(world.change_layer(1,0));assert!(receivers[0].try_recv().is_err());
        assert!(!world.change_layer(999,1));
    }

    #[test]
    fn npc_access_rechecks_layer_even_with_stale_announced_handle() {
        let (mut world,_)=test_world();let npc=NPC_HANDLE_BASE;
        world.npcs.insert(npc,NpcEntity {handle:npc,npc_id:1001,name:"Fixture".into(),x:0.0,y:0.0,z:0.0,creature:CreatureInfo::default()});
        world.update_visibility();assert_eq!(world.visible_npc(1,npc).unwrap().0,1001);
        world.change_layer(1,1);world.players.get_mut(&1).unwrap().visible.insert(npc);
        assert!(world.visible_npc(1,npc).is_none());
        world.change_layer(1,0);assert!(world.visible_npc(1,npc).is_some());
        world.players.get_mut(&1).unwrap().motion=Motion::at(1000.0,0.0);
        assert!(world.visible_npc(1,npc).is_none());
    }

    #[test]
    fn damage_is_positive() {
        for _ in 0..100 {
            assert!(roll_damage(1, 1000) >= 1);
            let d = roll_damage(100, 20);
            assert!((80..=100).contains(&d));
        }
    }

    fn restoration_fixture()->(rz_rappelz::restoration::Restoration,game::CsSkill) {
        (rz_rappelz::restoration::Restoration{id:3212,mp_base:0,mp_per_level:5,cast_base:150,cast_per_level:-5,
            cooldown:2500,group:103,minimum_level:0,minimum_hp:0,minimum_mp:0,amount_base:2000.,amount_per_level:1500.,..Default::default()},
        game::CsSkill{skill_id:3212,caster:1,target:1,skill_level:1,..Default::default()})
    }
    #[test]
    fn late_cast_observer_receives_enters_then_remaining_cast_and_one_fire() {
        use rz_proto::restoration::{decode,Phase};
        let (mut w,mut rx)=test_world();let (body,q)=corpse_fixture(&mut w);
        w.change_layer(2,1);for r in &mut rx {while r.try_recv().is_ok(){}}
        let now=w.cast_clock();assert!(w.begin_restoration(1,&game::CsSkill{target:body,..restoration_fixture().1},q.clone(),vec![],now));
        assert!(rx[1].try_recv().is_err());w.started-=std::time::Duration::from_millis(400);
        w.change_layer(2,0);
        let packets:Vec<_>=std::iter::from_fn(||rx[1].try_recv().ok()).collect();
        let at=packets.iter().position(|p|p.id==game::id::TS_SC_SKILL).expect("late observer missed active cast");
        for handle in [1,body] {assert!(packets[..at].iter().any(|p|p.id==msg::id::TS_SC_ENTER && msg::ScEnter::from_packet(p).unwrap().handle==handle));}
        let Phase::Casting(left)=decode(&game::ScSkill::from_packet(&packets[at]).unwrap()).unwrap() else{panic!("active cast required")};
        assert!(left>0 && left<q.cast);w.query(2,1);w.update_visibility();
        assert!(!std::iter::from_fn(||rx[1].try_recv().ok()).any(|p|p.id==game::id::TS_SC_SKILL),"query replayed casting");
        w.tick_restorations(now+u64::from(q.cast));
        let packets:Vec<_>=std::iter::from_fn(||rx[1].try_recv().ok()).collect();
        let events:Vec<_>=packets.iter().filter(|p|p.id==game::id::TS_SC_SKILL).map(|p|decode(&game::ScSkill::from_packet(p).unwrap()).unwrap()).collect();
        assert_eq!(events,vec![Phase::CorpseFire{mana:50,amount:320}]);assert!(!packets.iter().any(|p|p.id==game::id::TS_SC_SKILL_LIST));
        w.update_visibility();assert!(rx[1].try_recv().is_err());
    }
    #[test]
    fn cast_observer_losing_only_target_is_canceled_and_can_resubscribe() {
        use rz_proto::restoration::{decode,Phase};
        let (mut w,mut rx)=test_world();let (body,q)=corpse_fixture(&mut w);w.visibility_distance=100.;
        w.players.get_mut(&2).unwrap().motion=Motion::at(-80.,0.);w.update_visibility();
        for r in &mut rx {while r.try_recv().is_ok(){}}
        assert!(w.begin_restoration(1,&game::CsSkill{target:body,..restoration_fixture().1},q.clone(),vec![],w.cast_clock()));
        while rx[1].try_recv().is_ok(){}
        // Caster is still visible at 95 units, corpse is hidden at 105 units.
        w.players.get_mut(&2).unwrap().motion=Motion::at(-95.,0.);w.update_visibility();
        let packets:Vec<_>=std::iter::from_fn(||rx[1].try_recv().ok()).collect();
        assert!(w.can_see(2,1,w.now()) && !w.can_see(2,body,w.now()));
        assert_eq!(packets.iter().filter(|p|p.id==game::id::TS_SC_SKILL).map(|p|decode(&game::ScSkill::from_packet(p).unwrap()).unwrap()).collect::<Vec<_>>(),vec![Phase::Cancel]);
        w.update_visibility();w.query(2,body);assert!(rx[1].try_recv().is_err());
        w.players.get_mut(&2).unwrap().motion=Motion::at(-80.,0.);w.started-=std::time::Duration::from_millis(200);w.update_visibility();
        let packets:Vec<_>=std::iter::from_fn(||rx[1].try_recv().ok()).collect();
        assert_eq!(packets.iter().filter(|p|p.id==game::id::TS_SC_SKILL).count(),1);
        w.cancel_restoration(1);let packet=rx[1].try_recv().unwrap();assert_eq!(decode(&game::ScSkill::from_packet(&packet).unwrap()).unwrap(),Phase::Cancel);
        assert!(w.cast_cooldowns.is_empty());assert_eq!(w.players[&1].mp,20);
    }
    #[test]
    fn expired_cast_is_never_reintroduced_to_a_new_viewer() {
        let (mut w,mut rx)=test_world();let (d,r)=restoration_fixture();w.change_layer(2,1);
        for r in &mut rx {while r.try_recv().is_ok(){}}
        assert!(w.begin_restoration(1,&r,d.quote(1).unwrap(),vec![],w.cast_clock()));
        w.started-=std::time::Duration::from_secs(2);w.change_layer(2,0);
        assert!(!std::iter::from_fn(||rx[1].try_recv().ok()).any(|p|p.id==game::id::TS_SC_SKILL));
        w.tick_restorations(w.cast_clock());
        assert!(!std::iter::from_fn(||rx[1].try_recv().ok()).any(|p|p.id==game::id::TS_SC_SKILL));
    }
    #[test]
    fn viewer_crossing_only_target_boundary_at_fire_gets_cancel_instead_of_hidden_effect(){
        use rz_proto::restoration::{decode,Phase};
        let (mut w,mut rx)=test_world();let (body,q)=corpse_fixture(&mut w);w.visibility_distance=100.;
        w.players.get_mut(&2).unwrap().motion=Motion::at(-80.,0.);w.update_visibility();for r in &mut rx{while r.try_recv().is_ok(){}}
        let now=w.cast_clock();assert!(w.begin_restoration(1,&game::CsSkill{target:body,..restoration_fixture().1},q.clone(),vec![],now));while rx[1].try_recv().is_ok(){}
        w.players.get_mut(&2).unwrap().motion=Motion::at(-95.,0.);
        w.tick_restorations(now+u64::from(q.cast));
        let phases:Vec<_>=std::iter::from_fn(||rx[1].try_recv().ok()).filter(|p|p.id==game::id::TS_SC_SKILL).map(|p|decode(&game::ScSkill::from_packet(&p).unwrap()).unwrap()).collect();
        assert_eq!(phases,vec![Phase::Cancel]);assert_eq!(w.players[&1].mp,50);assert!(w.monsters[&body].corpse_consumed);
    }
    fn corpse_fixture(w:&mut World)->(u32,rz_rappelz::restoration::Quote){
        let h=test_monster(w);w.monsters.get_mut(&h).unwrap().hp=0;w.kill_monster(h,1,w.now());w.update_visibility();
        let (mut d,_)=restoration_fixture();d.corpse=true;d.range=192;d.cooldown=6000;d.cooldown_per_level=-200;d.amount_base=200.;d.amount_per_level=120.;
        (h,d.quote(1).unwrap())
    }
    #[test]
    fn corpse_requires_current_dead_visible_in_range_monster_and_rechecks_before_fire(){
        let (mut w,_)=test_world();let (h,q)=corpse_fixture(&mut w);let r=game::CsSkill{skill_id:3212,skill_level:1,caster:1,target:h,..Default::default()};
        for target in [1,2,h+1] {assert!(!w.begin_restoration(1,&game::CsSkill{target,..r.clone()},q.clone(),vec![],0));}
        w.players.get_mut(&1).unwrap().layer=1;assert!(!w.begin_restoration(1,&r,q.clone(),vec![],0));w.players.get_mut(&1).unwrap().layer=0;
        w.monsters.get_mut(&h).unwrap().hp=1;assert!(!w.begin_restoration(1,&r,q.clone(),vec![],0));w.monsters.get_mut(&h).unwrap().hp=0;
        assert!(w.begin_restoration(1,&r,q,vec![],0));w.players.get_mut(&1).unwrap().motion=Motion::at(250.,0.);w.tick_restorations(145);
        assert_eq!(w.players[&1].mp,20);assert!(!w.monsters[&h].corpse_consumed);assert!(w.cast_cooldowns.is_empty());
    }
    #[test]
    fn competing_casts_consume_one_body_and_restore_only_first_caster_without_duplicate_rewards(){
        let (mut w,mut rx)=test_world();let (h,q)=corpse_fixture(&mut w);
        for r in &mut rx {while r.try_recv().is_ok(){}}
        for caster in [1,2] {assert!(w.begin_restoration(caster,&game::CsSkill{skill_id:3212,skill_level:1,caster,target:h,..Default::default()},q.clone(),vec![],0));}
        w.tick_restorations(145);assert_eq!((w.players[&1].mp,w.players[&2].mp),(50,20));assert!(w.monsters[&h].corpse_consumed);assert!(w.casts.is_empty());
        assert!(w.cast_cooldowns.contains_key(&(1,103)));assert!(!w.cast_cooldowns.contains_key(&(2,103)));
        for r in &mut rx {let packets:Vec<_>=std::iter::from_fn(||r.try_recv().ok()).collect();
            let phases:Vec<_>=packets.iter().filter(|p|p.id==game::id::TS_SC_SKILL).map(|p|rz_proto::restoration::decode(&game::ScSkill::from_packet(p).unwrap()).unwrap()).collect();
            assert_eq!(phases,vec![rz_proto::restoration::Phase::Casting(145),rz_proto::restoration::Phase::Casting(145),rz_proto::restoration::Phase::CorpseFire{mana:50,amount:320},rz_proto::restoration::Phase::Cancel]);
            assert_eq!(packets.iter().filter(|p|p.id==msg::id::TS_SC_LEAVE && msg::ScLeave::from_packet(p).unwrap().handle==h).count(),1);
        }
        w.query(2,h);assert!(!w.can_see(2,h,w.now()));assert!(rx[1].try_recv().is_err());
    }
    #[test]
    fn corpse_expiry_or_new_death_generation_cancels_pending_cast_without_charge(){
        for expire in [false,true] {
            let (mut w,_)=test_world();let(h,q)=corpse_fixture(&mut w);let r=game::CsSkill{skill_id:3212,skill_level:1,caster:1,target:h,..Default::default()};
            assert!(w.begin_restoration(1,&r,q,vec![],0));
            if expire {w.started-=std::time::Duration::from_secs(4);}else{w.kill_monster(h,1,w.now());}
            w.tick_restorations(145);assert_eq!(w.players[&1].mp,20);assert!(!w.monsters[&h].corpse_consumed);assert!(w.cast_cooldowns.is_empty());
        }
    }
    #[test]
    fn consumed_body_keeps_original_respawn_timer_and_returns_alive_on_same_handle(){
        let(mut w,_)=test_world();let(h,q)=corpse_fixture(&mut w);let stamp=w.monsters[&h].dead_since.unwrap();let generation=w.monsters[&h].corpse_generation;
        assert!(w.begin_restoration(1,&game::CsSkill{skill_id:3212,skill_level:1,caster:1,target:h,..Default::default()},q,vec![],0));w.tick_restorations(145);
        assert_eq!(w.monsters[&h].dead_since,Some(stamp));w.tick_monsters(stamp+w.monsters[&h].respawn_secs*100);w.update_visibility();
        assert!(!w.monsters[&h].corpse_consumed);assert_eq!(w.monsters[&h].dead_since,None);assert_eq!(w.monsters[&h].hp,w.monsters[&h].info.hp);assert_eq!(w.monsters[&h].corpse_generation,generation);assert!(w.can_see(1,h,w.now()));
    }
    #[test]
    fn restoration_charges_once_at_fire_caps_mana_and_keeps_cooldown_across_handles() {
        use rz_proto::restoration::{decode,Phase};
        let (mut w,mut rx)=test_world();let (d,r)=restoration_fixture();let q=d.quote(1).unwrap();
        let known=vec![(3212,1,Some(q.clone()))];
        assert!(w.begin_restoration(1,&r,q.clone(),known.clone(),0));
        assert!(!w.begin_restoration(1,&r,q.clone(),known.clone(),0));
        assert_eq!(w.players[&1].mp,20);
        for r in &mut rx {assert_eq!(decode(&game::ScSkill::from_packet(&r.try_recv().unwrap()).unwrap()).unwrap(),Phase::Casting(145));}
        w.tick_restorations(144);assert_eq!(w.players[&1].mp,20);assert!(rx.iter_mut().all(|r|r.try_recv().is_err()));
        w.tick_restorations(145);assert_eq!(w.players[&1].mp,50);
        for r in &mut rx {assert_eq!(decode(&game::ScSkill::from_packet(&r.try_recv().unwrap()).unwrap()).unwrap(),Phase::Fire{mana:50,amount:3500});let h=game::ScHpMp::from_packet(&r.try_recv().unwrap()).unwrap();assert_eq!((h.mp,h.add_mp),(50,30));}
        let list=game::ScSkillList::from_packet(&rx[0].try_recv().unwrap()).unwrap();assert_eq!((list.skills[0].total_cool_time,list.skills[0].remain_cool_time),(2500,2500));assert!(rx[1].try_recv().is_err());
        w.tick_restorations(146);assert!(rx.iter_mut().all(|r|r.try_recv().is_err()));
        let mut p=w.remove_player(1).unwrap();p.handle=3;w.players.insert(3,p);
        let r=game::CsSkill{caster:3,target:3,..r};
        assert!(!w.begin_restoration(3,&r,q.clone(),known.clone(),200));
        assert!(w.begin_restoration(3,&r,q,known,2645));
    }
    #[test]
    fn restoration_refuses_forgery_and_rechecks_cost_and_state_before_fire() {
        let (mut w,_rx)=test_world();let (d,r)=restoration_fixture();let q=d.quote(1).unwrap();
        for invalid in [game::CsSkill{caster:2,..r.clone()},game::CsSkill{target:2,..r.clone()},game::CsSkill{layer:1,..r.clone()},game::CsSkill{x:f32::NAN,..r.clone()}] {assert!(!w.begin_restoration(1,&invalid,q.clone(),vec![],0));}
        w.players.get_mut(&1).unwrap().mp=4;assert!(!w.begin_restoration(1,&r,q.clone(),vec![],0));
        w.players.get_mut(&1).unwrap().mp=20;assert!(w.begin_restoration(1,&r,q,vec![],0));
        w.players.get_mut(&1).unwrap().mp=3;w.tick_restorations(145);
        assert_eq!(w.players[&1].mp,3);assert!(w.casts.is_empty());assert!(w.cast_cooldowns.is_empty());
    }
    #[test]
    fn canceled_hidden_layer_and_disconnected_casts_cannot_restore_or_charge() {
        let (mut w,mut rx)=test_world();let (d,r)=restoration_fixture();let q=d.quote(1).unwrap();
        assert!(w.begin_restoration(1,&r,q.clone(),vec![],0));w.cancel_restoration(1);w.tick_restorations(145);assert_eq!(w.players[&1].mp,20);assert!(w.cast_cooldowns.is_empty());
        assert!(w.begin_restoration(1,&r,q.clone(),vec![],200));w.change_layer(1,1);w.tick_restorations(345);assert_eq!(w.players[&1].mp,20);
        for r in &mut rx {while r.try_recv().is_ok(){}}
        let r=game::CsSkill{layer:1,..r};assert!(w.begin_restoration(1,&r,q.clone(),vec![],400));
        assert!(rx[1].try_recv().is_err());w.remove_player(1);w.tick_restorations(545);assert!(w.casts.is_empty());assert!(w.cast_cooldowns.is_empty());
    }
    #[tokio::test]
    async fn cast_handler_requires_learned_level_without_touching_unreachable_sql() {
        let (mut session,mut rx)=isolated_session(None);let (d,r)=restoration_fixture();
        std::sync::Arc::get_mut(&mut session.ctx).unwrap().data.restoration=Some(rz_rappelz::restoration::RestorationBook::from_definition(d));
        session.cast_skill(r.clone());assert_ne!(msg::ScResult::from_packet(&rx.try_recv().unwrap()).unwrap().result,0);
        while rx.try_recv().is_ok(){}
        session.in_game.as_mut().unwrap().character.set_extra("learned_skill_3212",1);
        session.cast_skill(game::CsSkill{skill_level:2,..r.clone()});assert_ne!(msg::ScResult::from_packet(&rx.try_recv().unwrap()).unwrap().result,0);while rx.try_recv().is_ok(){}
        session.cast_skill(r);assert_eq!(rx.try_recv().unwrap().id,game::id::TS_SC_SKILL);assert_eq!(msg::ScResult::from_packet(&rx.try_recv().unwrap()).unwrap().result,0);
        assert_eq!(session.ctx.world.lock().unwrap().players[&1].mp,20);
    }
}
