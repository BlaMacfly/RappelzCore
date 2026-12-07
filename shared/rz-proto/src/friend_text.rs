//! Amis et liste noire du client SFrame : pas de paquet dédié, tout passe par le chat
//! (docs/re/friend_protocol.md).
//!
//! - Serveur → client : TS_SC_CHAT (22), expéditeur `@FRIEND`, type 140, texte `FLIST|…`,
//!   `FSTATUS|…` ou `DLIST|…`. Ce type n'est jamais affiché dans la fenêtre de chat.
//! - Client → serveur : TS_CS_CHAT_REQUEST (20) de type 0, `/add_friend nom`,
//!   `/del_friend nom`, `/add_denial nom` et `/del_denial nom`.

use crate::msg::ScChat;

/// Expéditeur (chaîne 0xd36a00, masquée par l'affichage du chat FUN_0074bd30).
pub const SENDER: &str = "@FRIEND";
/// Type de chat aiguillé vers SFriendMgr et SCutMgr (FUN_006cac50, `cmp 0x8c`).
pub const CHAT_TYPE: u8 = 140;

/// Message système d'amis prêt à envoyer.
pub fn system(text: String) -> ScChat {
    ScChat { sender: SENDER.into(), chat_type: CHAT_TYPE, message: text }
}

/// Un nom ne contient pas le séparateur `|` du découpeur client (FUN_00a242c0).
fn field(s: &str) -> String {
    s.chars().filter(|&c| c != '|').collect()
}

/// `FLIST|nom|état|nom|état…` : remplace toute la liste d'amis (FUN_006f9d30) ; état 1 = en
/// ligne, 0 = hors ligne (membre +0x2c, comme la liste de guilde). `FLIST` seul vide la liste.
pub fn flist<'a>(friends: impl IntoIterator<Item = (&'a str, bool)>) -> String {
    let mut s = String::from("FLIST");
    for (name, online) in friends {
        s.push('|');
        s.push_str(&field(name));
        s.push('|');
        s.push(if online { '1' } else { '0' });
    }
    s
}

/// `FSTATUS|nom|état` : met à jour un ami déjà présent dans la liste (FUN_006f39d0).
pub fn fstatus(name: &str, online: bool) -> String {
    format!("FSTATUS|{}|{}", field(name), u8::from(online))
}

/// `DLIST|nom|nom…` : remplace toute la liste noire (SCutMgr, FUN_006f9c40). Un doublon
/// interrompt la lecture côté client, le serveur n'en envoie donc jamais.
pub fn dlist<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    let mut s = String::from("DLIST");
    for name in names {
        s.push('|');
        s.push_str(&field(name));
    }
    s
}

/// Commande d'amis envoyée par le client (FUN_006d2e60, cas 0x66).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    AddFriend(String),
    DelFriend(String),
    AddDenial(String),
    DelDenial(String),
}

impl Command {
    /// Reconnaît une commande d'amis ; `None` pour tout autre texte.
    pub fn parse(text: &str) -> Option<Self> {
        let rest = text.trim().strip_prefix('/')?;
        let (verb, arg) = rest.split_once(char::is_whitespace)?;
        let name = arg.trim();
        if name.is_empty() || name.contains(char::is_whitespace) {
            return None;
        }
        let name = name.to_string();
        Some(match verb.to_ascii_lowercase().as_str() {
            "add_friend" => Self::AddFriend(name),
            "del_friend" => Self::DelFriend(name),
            "add_denial" => Self::AddDenial(name),
            "del_denial" => Self::DelDenial(name),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Message;

    #[test]
    fn server_texts_match_the_client_parsers() {
        assert_eq!(flist([("Rtwo", true), ("A|b", false)]), "FLIST|Rtwo|1|Ab|0");
        assert_eq!(flist([]), "FLIST");
        assert_eq!(fstatus("Rtwo", false), "FSTATUS|Rtwo|0");
        assert_eq!(dlist(["Rtwo", "Zed"]), "DLIST|Rtwo|Zed");
        assert_eq!(dlist([]), "DLIST");
        let back = ScChat::from_packet(&system(fstatus("Rtwo", true)).to_packet()).unwrap();
        assert_eq!((back.sender.as_str(), back.chat_type, back.message.as_str()), ("@FRIEND", 140, "FSTATUS|Rtwo|1"));
    }

    #[test]
    fn client_commands_are_recognised() {
        assert_eq!(Command::parse("/add_friend Rtwo"), Some(Command::AddFriend("Rtwo".into())));
        assert_eq!(Command::parse("/del_friend Rtwo"), Some(Command::DelFriend("Rtwo".into())));
        assert_eq!(Command::parse("/add_denial  Rtwo "), Some(Command::AddDenial("Rtwo".into())));
        assert_eq!(Command::parse("/del_denial Rtwo"), Some(Command::DelDenial("Rtwo".into())));
        for bad in ["/add_friend", "/add_friend ", "/add_friend a b", "/friend Rtwo", "add_friend Rtwo"] {
            assert_eq!(Command::parse(bad), None, "{bad}");
        }
    }
}
