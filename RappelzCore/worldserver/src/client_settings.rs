//! Réglages du client gardés par le serveur : raccourcis, touches (`docs/re/settings_protocol.md`).
//!
//! Le client envoie quatre chaînes par TS_CS_SET_PROPERTY (508) quand elles changent. Le serveur ne les
//! interprète pas : il les range dans `character_account_data` (rz_database::account_data), comme
//! AzerothCore pour les données que téléverse le client WoW, et les renvoie à la connexion en
//! TS_SC_PROPERTY (507) chaîne. La fenêtre des raccourcis du client (FUN_00794a90) les relit alors.
//!
//! Ordre : l'envoi se fait en fin de connexion, après l'inventaire, les compétences et les créatures.
//! Le client retrouve un raccourci d'objet par son uid, de compétence par la liste du joueur, de
//! compétence de créature par `socket[0]` de la carte puis la fiche de créature (301). Un raccourci
//! introuvable est abandonné, et le client renverrait aussitôt la liste amputée (FUN_007996d0).

use std::collections::BTreeMap;

use anyhow::Result;
use rz_database::account_data;
use rz_proto::msg;

use crate::session::Session;

/// Nom envoyé par le client ↔ type AzerothCore par personnage. Ce sont les seuls noms que le client
/// envoie (appelants de FUN_006c4c90) ; tout autre nom est refusé.
const NAMES: [(&str, u8); 4] = [
    ("client_info", account_data::CONFIG),
    ("current_key", account_data::BINDINGS),
    ("saved_key", account_data::MACROS),
    ("quick_slot", account_data::LAYOUT),
];

/// Taille acceptée pour une valeur (borne du serveur) : 96 raccourcis tiennent en ~4 Kio.
pub const MAX_LEN: usize = 16 * 1024;

pub fn kind_of(name: &str) -> Option<u8> {
    NAMES.iter().find(|(n, _)| *n == name).map(|&(_, k)| k)
}

pub fn name_of(kind: u8) -> Option<&'static str> {
    NAMES.iter().find(|&&(_, k)| k == kind).map(|&(n, _)| n)
}

/// Copie en mémoire des réglages du personnage, par type.
#[derive(Clone, Debug, Default)]
pub struct ClientSettings(BTreeMap<u8, Vec<u8>>);

/// Suite à donner à un TS_CS_SET_PROPERTY.
#[derive(Debug, PartialEq, Eq)]
pub enum Update {
    /// Écrire ce type en base.
    Store(u8),
    /// Valeur identique à celle gardée : rien à faire.
    Unchanged,
    /// Nom hors de la liste : le client ne peut pas modifier d'autres propriétés.
    UnknownName,
    TooLong,
}

impl ClientSettings {
    /// Lignes lues en base ; les types sans nom Rappelz sont ignorés.
    pub fn from_rows(rows: Vec<(u8, Vec<u8>)>) -> Self {
        Self(rows.into_iter().filter(|(k, _)| name_of(*k).is_some()).collect())
    }

    pub fn check(&self, name: &str, value: &[u8]) -> Update {
        let Some(kind) = kind_of(name) else { return Update::UnknownName };
        if value.len() > MAX_LEN {
            return Update::TooLong;
        }
        if self.0.get(&kind).is_some_and(|v| v == value) {
            return Update::Unchanged;
        }
        Update::Store(kind)
    }

    pub fn set(&mut self, kind: u8, value: Vec<u8>) {
        self.0.insert(kind, value);
    }

    /// Propriétés à renvoyer, dans l'ordre des types : `quick_slot` (6) en dernier.
    pub fn properties(&self, handle: u32) -> Vec<msg::ScProperty> {
        self.0
            .iter()
            .filter_map(|(k, v)| name_of(*k).map(|name| msg::ScProperty { handle, name: name.into(), value: 0, text: Some(v.clone()) }))
            .collect()
    }
}

impl Session {
    /// TS_CS_SET_PROPERTY (508) : enregistre un réglage du client s'il a changé.
    pub(crate) async fn set_client_setting(&mut self, req: msg::CsSetProperty) -> Result<()> {
        let Some(g) = self.in_game.as_mut() else { return Ok(()) };
        match g.client_settings.check(&req.name, &req.value) {
            Update::Store(kind) => {
                account_data::save(&self.ctx.chars, g.character.guid, kind, &req.value).await?;
                tracing::debug!("{} : réglage {} enregistré ({} octets)", self.addr, req.name, req.value.len());
                g.client_settings.set(kind, req.value);
            }
            Update::Unchanged => {}
            Update::UnknownName => tracing::warn!("{} : propriété « {} » refusée (réglages du client seulement)", self.addr, req.name),
            Update::TooLong => tracing::warn!("{} : réglage {} refusé ({} octets > {MAX_LEN})", self.addr, req.name, req.value.len()),
        }
        Ok(())
    }

    /// Renvoie les réglages gardés ; à appeler une fois objets, compétences et créatures envoyés.
    pub(crate) fn send_client_settings(&self) {
        let Some(g) = &self.in_game else { return };
        for p in g.client_settings.properties(g.handle) {
            self.send(&p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rz_proto::Message;

    #[test]
    fn only_client_settings_are_accepted() {
        let mut s = ClientSettings::default();
        assert_eq!(s.check("gold", b"999999"), Update::UnknownName);
        assert_eq!(s.check("quick_slot", &vec![b'1'; MAX_LEN + 1]), Update::TooLong);
        assert_eq!(s.check("quick_slot", b"QS2=0,2,0|CLIENTVER=2|"), Update::Store(account_data::LAYOUT));
        s.set(account_data::LAYOUT, b"QS2=0,2,0|CLIENTVER=2|".to_vec());
        assert_eq!(s.check("quick_slot", b"QS2=0,2,0|CLIENTVER=2|"), Update::Unchanged);
        assert_eq!(s.check("saved_key", b""), Update::Store(account_data::MACROS));
    }

    #[test]
    fn stored_settings_come_back_as_strings_quick_slot_last() {
        let rows = vec![
            (account_data::LAYOUT, b"QS2=1,0,42|CLIENTVER=2|".to_vec()),
            (account_data::CONFIG, b"CLIENTVER=2|".to_vec()),
            // Type AzerothCore sans équivalent Rappelz (chat) : jamais renvoyé.
            (7, b"x".to_vec()),
            (account_data::BINDINGS, vec![b'K', 0x81, b'|']),
        ];
        let props = ClientSettings::from_rows(rows).properties(9);
        let names: Vec<_> = props.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["client_info", "current_key", "quick_slot"]);
        let back = msg::ScProperty::from_packet(&props[1].to_packet()).unwrap();
        assert_eq!((back.handle, back.text), (9, Some(vec![b'K', 0x81, b'|'])));
    }
}
