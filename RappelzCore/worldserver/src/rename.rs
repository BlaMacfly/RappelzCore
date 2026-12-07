//! Renommage de la créature invoquée (docs/re/summon_protocol.md §15) : l'objet « Change-Nom de
//! Créature » (920004, 950079 : option 115) ouvre la saisie du client par TS_SC_SHOW_SUMMON_NAME_CHANGE
//! (322, handle de la créature). Le client renvoie TS_CS_CHANGE_SUMMON_NAME (323, nom seul).
//!
//! Le serveur valide le nom, l'enregistre (`character_pet.name`, `renamed`), consomme l'objet, puis
//! renvoie la fiche 301 : le client met à jour sa fiche existante sur place (FUN_0070ffd0) [O].

use anyhow::Result;
use rz_database::pets;
use rz_proto::msg;
use rz_proto::msg_game::{self as game, id as gid};

use crate::gameplay::ITEM_HANDLE_BASE;
use crate::session::Session;
use crate::summons::{summon_handle, SUMMON_HANDLE_BASE};

/// Longueur maximale : char[19] dans 301 / 323, et limite de la saisie du client (0x12) [O].
pub const MAX_LEN: usize = 18;
/// Longueur minimale, comme `MinPetName` d'AzerothCore (texte 117 : nom trop court) [D].
pub const MIN_LEN: usize = 2;

/// Texte 117.
const TOO_SHORT: &str = "Ce nom de créature est trop court.";
/// Texte 128.
const INVALID: &str = "Ce nom est invalide.";

/// Règles du nom : lettres et chiffres, `MIN_LEN` à `MAX_LEN` caractères, `MAX_LEN` octets une fois encodé.
pub fn check_name(name: &str) -> std::result::Result<(), &'static str> {
    if name.chars().count() < MIN_LEN {
        return Err(TOO_SHORT);
    }
    if rz_proto::packet::encode_str(name).len() > MAX_LEN || !name.chars().all(char::is_alphanumeric) {
        return Err(INVALID);
    }
    Ok(())
}

impl Session {
    /// Objet de renommage utilisé : il faut une créature invoquée. Ouvre la saisie (322) sans rien consommer.
    pub(crate) fn offer_rename(&mut self, item_guid: u32) -> std::result::Result<(), &'static str> {
        let Some(g) = &self.in_game else { return Err("Hors du monde.") };
        let summoned = self.ctx.world.lock().unwrap().summoned_by(g.handle);
        let Some(&handle) = summoned.first() else { return Err("Aucune créature invoquée.") };
        let card = handle - SUMMON_HANDLE_BASE;
        if !g.pets.iter().any(|p| p.card == card) {
            return Err("Aucune créature invoquée.");
        }
        self.in_game.as_mut().unwrap().rename_ticket = Some((item_guid, card));
        self.send(&game::Handle::<{ gid::TS_SC_SHOW_SUMMON_NAME_CHANGE }>(handle));
        Ok(())
    }

    /// TS_CS_CHANGE_SUMMON_NAME : nom saisi après un 322.
    pub(crate) async fn rename_summon(&mut self, name: String) -> Result<()> {
        let refusal = match self.try_rename(&name).await? {
            Ok(()) => return Ok(()),
            Err(why) => why,
        };
        self.send(&msg::ScResult { request: gid::TS_CS_CHANGE_SUMMON_NAME, result: msg::result::INVALID_TEXT, value: 0 });
        if let Some(g) = &self.in_game {
            self.ctx.world.lock().unwrap().notify(g.handle, refusal);
        }
        Ok(())
    }

    async fn try_rename(&mut self, name: &str) -> Result<std::result::Result<(), &'static str>> {
        let ctx = self.ctx.clone();
        let Some(g) = &mut self.in_game else { return Ok(Err("Hors du monde.")) };
        // Un seul nom par objet utilisé : le ticket est repris dans tous les cas.
        let Some((item_guid, card)) = g.rename_ticket.take() else { return Ok(Err("Aucun renommage en cours.")) };
        if !g.items.iter().any(|i| i.guid == item_guid && i.in_bag()) {
            return Ok(Err("L'objet de renommage n'est plus dans le sac."));
        }
        let handle = summon_handle(card);
        let master = g.handle;
        if !ctx.world.lock().unwrap().summons.get(&handle).is_some_and(|s| s.master == master) {
            return Ok(Err("Aucune créature invoquée."));
        }
        if let Err(why) = check_name(name) {
            return Ok(Err(why));
        }
        // Le nom d'abord : un échec SQL ne coûte pas l'objet.
        pets::rename(&ctx.chars, card, name).await?;
        self.consume_stack(item_guid).await?;
        let g = self.in_game.as_mut().unwrap();
        let Some(pet) = g.pets.iter_mut().find(|p| p.card == card) else { return Ok(Ok(())) };
        pet.name = name.to_string();
        let info = game::ScAddSummonInfo {
            card_handle: ITEM_HANDLE_BASE + card,
            summon_handle: handle,
            name: pet.name.clone(),
            code: pet.entry as i32,
            level: i32::from(pet.level),
            sp: 0,
        };
        self.send(&info);
        let mut w = ctx.world.lock().unwrap();
        // Les prochaines apparitions (ENTER) portent le nouveau nom [D].
        if let Some(s) = w.summons.get_mut(&handle) {
            s.name = name.to_string();
        }
        // Texte 132.
        w.notify(master, &format!("La créature a été renommée et s'appelle désormais : {name}"));
        Ok(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summon_names() {
        assert_eq!(check_name("Médor"), Ok(()));
        assert_eq!(check_name("Loup2"), Ok(()));
        assert_eq!(check_name("A"), Err(TOO_SHORT));
        assert_eq!(check_name(""), Err(TOO_SHORT));
        assert_eq!(check_name("Loup Bleu"), Err(INVALID));
        assert_eq!(check_name("a<b>"), Err(INVALID));
        assert_eq!(check_name(&"a".repeat(18)), Ok(()));
        assert_eq!(check_name(&"a".repeat(19)), Err(INVALID));
    }
}
