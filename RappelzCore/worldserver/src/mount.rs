//! Monture sur créature (docs/re/summon_protocol.md §17) : le joueur monte sa créature invoquée si
//! elle est une monture (`is_riding_only` ≥ 1). Le client n'a pas de paquet de demande : le bouton
//! (SGameLocalPlayer, entrée 0x2ac) envoie TS_CS_CHAT_REQUEST de type 0 avec le texte
//! `/mount_creature` ou `/unmount_creature`, sans argument.
//!
//! Le serveur répond par TS_SC_MOUNT_SUMMON (320) ou TS_SC_UNMOUNT_SUMMON (321) à tous ceux qui
//! voient le cavalier ou sa monture. Pendant la monte, la créature suit exactement son cavalier et ne
//! combat pas ; le cavalier prend la vitesse de la monture [D].

use std::collections::HashSet;

use rz_proto::msg_game as game;
use rz_proto::msg::Message;
use rz_proto::RawPacket;

use crate::session::Session;
use crate::world::{Motion, World};

/// Commandes envoyées par le client (chaînes 0xd62c40 / 0xd62c50) [O].
pub const MOUNT: &str = "/mount_creature";
pub const UNMOUNT: &str = "/unmount_creature";
/// Le client exige au plus 36 unités entre le joueur et sa créature (FUN_006c6b20, texte 0x178) [O] ;
/// marge pour le décalage réseau [D].
pub const MOUNT_RANGE: f32 = 36.0 + 24.0;
/// Compétences permises à cheval : invoquer et renvoyer (renvoyer fait d'abord descendre) [D].
const ALLOWED_SKILLS: [u16; 2] = [4001, 4002];

/// Textes du client (String.dbc) ; les versions françaises servent quand la table est en anglais.
mod text {
    pub const CANT_RIDE: (i32, &str) = (0x177, "Vous ne pouvez pas monter cette créature.");
    pub const TOO_FAR: (i32, &str) = (0x178, "Vous êtes trop loin pour monter cette créature.");
    pub const RIDING: (i32, &str) = (0x16f, "Action impossible en chevauchant une monture.");
    /// Texte 0x16a, sans table côté monde.
    pub const FELL: &str = "Vous êtes tombé de votre monture. Aïe !";
}

/// État d'une créature montée.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ridden {
    /// Vitesse de base du cavalier pendant la monte.
    pub speed: u8,
    /// Vitesse de base avant la monte, rendue à la descente.
    pub rider_speed: u8,
}

/// `Some(true)` : monter, `Some(false)` : descendre. Un éventuel argument est ignoré.
pub fn command(text: &str) -> Option<bool> {
    let word = text.split_whitespace().next()?;
    match word {
        MOUNT => Some(true),
        UNMOUNT => Some(false),
        _ => None,
    }
}

/// Compétence refusée à cheval ?
pub fn forbidden_skill(skill_id: u16) -> bool {
    !ALLOWED_SKILLS.contains(&skill_id)
}

impl World {
    /// Créature montée par `rider`.
    pub fn mount_of(&self, rider: u32) -> Option<u32> {
        self.summons.values().find(|s| s.master == rider && s.ridden.is_some()).map(|s| s.handle)
    }

    /// Vitesse de base de `rider` s'il est monté.
    pub fn riding_speed(&self, rider: u32) -> Option<u8> {
        self.summons.values().filter(|s| s.master == rider).find_map(|s| s.ridden).map(|r| r.speed)
    }

    /// À tous ceux qui voient le cavalier ou sa monture, et au cavalier.
    fn to_rider_and_mount(&self, rider: u32, summon: u32, packet: &RawPacket) {
        for p in self.players.values() {
            if p.handle == rider || p.visible.contains(&rider) || p.visible.contains(&summon) {
                let _ = p.tx.send(packet.clone());
            }
        }
    }

    /// Monte `summon` (créature vivante de `rider`) : les deux sont posés à la position du cavalier.
    pub fn mount(&mut self, rider: u32, summon: u32, speed: u8) -> bool {
        let now = self.now();
        let own = self.summons.get(&summon).is_some_and(|s| s.master == rider && s.hp > 0 && s.ridden.is_none());
        if !own || self.mount_of(rider).is_some() {
            return false;
        }
        let Some(p) = self.players.get_mut(&rider).filter(|p| p.hp > 0) else { return false };
        let (x, y) = p.motion.position(now);
        p.motion = Motion::at(x, y);
        p.attack_target = None;
        let (rider_speed, layer) = (p.move_speed, p.layer);
        p.move_speed = speed;
        let s = self.summons.get_mut(&summon).unwrap();
        s.ridden = Some(Ridden { speed, rider_speed });
        s.attack_target = None;
        s.layer = layer;
        s.motion = Motion::at(x, y);
        let packet = game::ScMountSummon { handle: rider, summon_handle: summon, x, y, success: 1 }.to_packet();
        self.to_rider_and_mount(rider, summon, &packet);
        self.publish_stats(rider);
        true
    }

    /// Fait descendre le cavalier de `summon` ; faux si elle n'était pas montée.
    pub fn unmount(&mut self, summon: u32) -> bool {
        let Some(s) = self.summons.get_mut(&summon) else { return false };
        let Some(r) = s.ridden.take() else { return false };
        let rider = s.master;
        if let Some(p) = self.players.get_mut(&rider) {
            p.move_speed = r.rider_speed;
        }
        let packet = game::ScUnmountSummon { handle: rider, summon_handle: summon, flag: 0 }.to_packet();
        self.to_rider_and_mount(rider, summon, &packet);
        self.publish_stats(rider);
        true
    }

    /// Fait descendre `rider` s'il est monté.
    pub fn dismount(&mut self, rider: u32) -> bool {
        self.mount_of(rider).is_some_and(|m| self.unmount(m))
    }

    /// Monture tuée : le cavalier tombe (texte 0x16a).
    pub(crate) fn mount_died(&mut self, summon: u32) {
        let rider = self.summons.get(&summon).map(|s| s.master);
        if self.unmount(summon) {
            if let Some(rider) = rider {
                self.notify(rider, text::FELL);
            }
        }
    }

    /// Lien cavalier ↔ monture pour un observateur qui vient de découvrir l'un des deux : `success` 0,
    /// le client lie sans reposer ni afficher 0x168 (FUN_006afa10) [O]. Les ENTER doivent précéder.
    pub(crate) fn mount_links(&self, observer: u32, visible: &HashSet<u32>, fresh: &[u32], now: u32) -> Vec<RawPacket> {
        self.summons
            .values()
            .filter(|s| s.ridden.is_some() && visible.contains(&s.handle))
            .filter(|s| s.master == observer || visible.contains(&s.master))
            .filter(|s| fresh.contains(&s.handle) || fresh.contains(&s.master))
            .map(|s| {
                let (x, y) = s.motion.position(now);
                game::ScMountSummon { handle: s.master, summon_handle: s.handle, x, y, success: 0 }.to_packet()
            })
            .collect()
    }
}

impl Session {
    fn mount_text(&self, (id, fallback): (i32, &'static str)) -> String {
        let t = self.ctx.data.strings.get(id);
        // La table du client peut être restée en anglais pour ces textes.
        if t.is_empty() || t.is_ascii() { fallback.to_string() } else { t.to_string() }
    }

    /// `/mount_creature` ou `/unmount_creature`.
    pub(crate) fn mount_command(&mut self, up: bool) {
        let Some(g) = &self.in_game else { return };
        let handle = g.handle;
        let refusal = if up { self.try_mount(handle) } else { self.try_unmount(handle) };
        if let Err(why) = refusal {
            self.ctx.world.lock().unwrap().notify(handle, &why);
        }
    }

    fn try_unmount(&self, handle: u32) -> Result<(), String> {
        if self.ctx.world.lock().unwrap().dismount(handle) {
            tracing::info!("monture : {handle} descend");
            Ok(())
        } else {
            Err("Vous n'êtes pas sur une monture.".into())
        }
    }

    fn try_mount(&self, handle: u32) -> Result<(), String> {
        let mut world = self.ctx.world.lock().unwrap();
        let now = world.now();
        if world.mount_of(handle).is_some() {
            return Err("Vous êtes déjà sur une monture.".into());
        }
        let Some(p) = world.players.get(&handle).filter(|p| p.hp > 0) else { return Ok(()) };
        let (px, py) = p.motion.position(now);
        let summoned = world.summoned_by(handle);
        if summoned.is_empty() {
            return Err("Aucune créature invoquée.".into());
        }
        // Le client ne précise pas la créature : la première monture vivante.
        let mount = summoned.iter().filter_map(|h| world.summons.get(h)).find(|s| {
            s.hp > 0 && self.ctx.data.creatures.get(s.code).is_some_and(|d| d.rideable())
        });
        let Some(s) = mount else { return Err(self.mount_text(text::CANT_RIDE)) };
        let (sx, sy) = s.motion.position(now);
        if (sx - px).powi(2) + (sy - py).powi(2) > MOUNT_RANGE.powi(2) {
            return Err(self.mount_text(text::TOO_FAR));
        }
        let (summon, code) = (s.handle, s.code);
        let def = self.ctx.data.creatures.get(code).copied().unwrap_or_default();
        // Jamais plus lent qu'à pied [D].
        let speed = def.riding_speed().max(i32::from(self.ctx.settings.move_speed)).clamp(1, 255) as u8;
        if world.mount(handle, summon, speed) {
            tracing::info!("monture : {handle} monte {summon} (créature {code}, vitesse {speed})");
        }
        Ok(())
    }

    /// Attaque ou compétence du joueur à cheval : refusée (texte 0x16f), comme le client [O].
    pub(crate) fn refuse_if_riding(&self, handle: u32) -> bool {
        let world = self.ctx.world.lock().unwrap();
        if world.mount_of(handle).is_none() {
            return false;
        }
        world.notify(handle, &self.mount_text(text::RIDING));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands() {
        assert_eq!(command("/mount_creature"), Some(true));
        assert_eq!(command("/unmount_creature"), Some(false));
        assert_eq!(command("/mount_creature Médor"), Some(true));
        assert_eq!(command("/mount_creatures"), None);
        assert_eq!(command("bonjour"), None);
        assert_eq!(command(""), None);
        assert!(!forbidden_skill(4002) && !forbidden_skill(4001) && forbidden_skill(6908));
    }
}
