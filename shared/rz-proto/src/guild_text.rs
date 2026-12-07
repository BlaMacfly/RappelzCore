//! Guilde du client SFrame : comme le groupe, elle n'a aucun paquet dédié et passe par le chat
//! (docs/re/guild_protocol.md).
//!
//! - Serveur → client : TS_SC_CHAT (22), expéditeur `@GUILD`, type 110, texte `COMMANDE|champ|…`.
//! - Client → serveur : TS_CS_CHAT_REQUEST (20) de type 0, commandes `/gcreate`, `/ginvite`,
//!   `/gjoin`… et `/guild_kick`, `/guild_leave`, `/guild_disband` des boîtes de confirmation.

use crate::msg::ScChat;

/// Expéditeur reconnu par le préfiltre du chat (FUN_00a26e60, chaîne 0xd369e0).
pub const SENDER: &str = "@GUILD";
/// Type de chat aiguillé vers SGuildMgr (FUN_006cac50, `cmp 0x6e`).
pub const CHAT_TYPE: u8 = 110;
/// Longueur de la colonne AzerothCore `guild.name`.
pub const MAX_NAME: usize = 24;
/// Longueur de la colonne AzerothCore `guild.motd`, qui garde l'annonce.
pub const MAX_NOTICE: usize = 128;
/// Classe du chef dans la liste des membres (FUN_00843930 : 7 = chef de guilde).
pub const LEADER_CLASS: i32 = 7;

/// Message système de guilde prêt à envoyer.
pub fn system(text: String) -> ScChat {
    ScChat { sender: SENDER.into(), chat_type: CHAT_TYPE, message: text }
}

/// Un champ ne contient ni le séparateur `|`, ni `"` et `\`, que le découpeur du client peut
/// traiter à part.
fn field(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, '|' | '"' | '\\')).collect()
}

/// Nom de guilde acceptable : 1 à 24 caractères imprimables, sans `|`, `"` ni `\`.
pub fn valid_name(name: &str) -> bool {
    let n = name.chars().count();
    (1..=MAX_NAME).contains(&n) && field(name) == name && name.chars().all(|c| !c.is_control())
}

/// Annonce acceptable : 128 caractères au plus, sans caractère de contrôle (le séparateur et
/// les guillemets sont retirés à l'envoi).
pub fn valid_notice(text: &str) -> bool {
    text.chars().count() <= MAX_NOTICE && text.chars().all(|c| !c.is_control())
}

/// Membre de la liste de guilde : 10 champs de GMEMBER et MINFO (FUN_006f28b0, FUN_006fd320).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemberLine {
    /// 0 = hors ligne.
    pub handle: u32,
    pub name: String,
    pub level: i32,
    pub job: i32,
    /// +0x34 : 7 = chef, 1 à 6 = groupe de permissions.
    pub class: i32,
    pub online: bool,
}

/// `GMEMBER|handle|nom|niveau|métier|classe|f6|f7|f8|f9|en_ligne` ; ajoute ou met à jour un membre.
/// f6 à f9 (membre +0x58 à +0x64) sont inconnus, envoyés à 0.
pub fn member(m: &MemberLine) -> String {
    format!("GMEMBER|{}|{}|{}|{}|{}|0|0|0|0|{}", m.handle, field(&m.name), m.level, m.job, m.class, u8::from(m.online))
}

/// `GINFO|id|guilde|chef|f4|annonce|f6|f7|url` ; f4, f6 et f7 inconnus (0), pas d'URL.
pub fn info(id: u32, guild: &str, leader: &str, notice: &str) -> String {
    format!("GINFO|{id}|{}|{}|0|{}|0|0|", field(guild), field(leader), field(notice))
}

/// `CREATE|guilde` : le client devient chef de la guilde et ouvre la fenêtre de guilde.
pub fn create(guild: &str) -> String {
    format!("CREATE|{}", field(guild))
}

/// `INVITE|inviteur|guilde|id|clé` ; la réponse du client est `/gjoin id clé` ou `/gjoin id`.
pub fn invite(inviter: &str, guild: &str, id: u32, key: u32) -> String {
    format!("INVITE|{}|{}|{id}|{key}", field(inviter), field(guild))
}

/// `JOIN|guilde`, au nouveau membre.
pub fn join(guild: &str) -> String {
    format!("JOIN|{}", field(guild))
}

/// `NEW|membre`, aux membres déjà présents.
pub fn new_member(member: &str) -> String {
    format!("NEW|{}", field(member))
}

/// `LEAVE|membre` ; le client qui se reconnaît vide sa guilde (FUN_006f6c40).
pub fn leave(member: &str) -> String {
    format!("LEAVE|{}", field(member))
}

/// `KICK|guilde|membre` ; le client lit le membre au 3e champ.
pub fn kick(guild: &str, member: &str) -> String {
    format!("KICK|{}|{}", field(guild), field(member))
}

/// `PROMOTE|guilde|nouveau_chef`.
pub fn promote(guild: &str, leader: &str) -> String {
    format!("PROMOTE|{}|{}", field(guild), field(leader))
}

/// `DESTROY|guilde` : le client vide sa guilde.
pub fn destroy(guild: &str) -> String {
    format!("DESTROY|{}", field(guild))
}

/// `LOGIN|guilde|membre`.
pub fn login(guild: &str, member: &str) -> String {
    format!("LOGIN|{}|{}", field(guild), field(member))
}

/// `LOGOUT|membre`.
pub fn logout(member: &str) -> String {
    format!("LOGOUT|{}", field(member))
}

/// `CHANGE_LEVEL|membre|niveau`.
pub fn change_level(member: &str, level: i32) -> String {
    format!("CHANGE_LEVEL|{}|{level}", field(member))
}

/// `NOTICE|texte` : nouvelle annonce de guilde.
pub fn notice(text: &str) -> String {
    format!("NOTICE|{}", field(text))
}

/// Erreurs affichées par le client (FUN_008d0120) avec leur texte de String.dbc.
pub mod error {
    /// 0x1af.
    pub const ALREADY_EXIST: &str = "ALREADY_EXIST";
    /// 0x1b0 (orthographe du client).
    pub const INVALID_NAME: &str = "INVLIAD_GUILD_NAME";
    /// 0x6f.
    pub const MAX: &str = "ERROR_MAX";
    /// 0x26d.
    pub const ALREADY_MEMBER: &str = "ERROR_ALREADY_GUILD_MEMBER";
    /// 0x26d.
    pub const TARGET_ANOTHER: &str = "ERROR_TARGET_ANOTHER";
    /// 0x275.
    pub const INVALID_GUILD: &str = "ERROR_INVALID_GUILD";
    /// Lu par SGuildMgr (FUN_006f40c0).
    pub const PERMISSION: &str = "ERROR_PERMISSION";
}

/// Commande de guilde envoyée par le client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Create(String),
    Invite(String),
    /// Réponse à INVITE : `key` absent = refus.
    Join { guild: u32, key: Option<u32> },
    Kick(String),
    Leave,
    Destroy,
    Promote(String),
    Notice(String),
    /// Demande d'icône (`/gicon id`), envoyée par le client pour toute guilde inconnue.
    Icon(u32),
}

impl Command {
    /// Reconnaît une commande de guilde ; `None` pour tout autre texte.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let rest = text.strip_prefix('/')?;
        let (verb, arg) = match rest.split_once(char::is_whitespace) {
            Some((v, a)) => (v, a.trim()),
            None => (rest, ""),
        };
        let name = || (!arg.is_empty()).then(|| arg.to_string());
        Some(match verb.to_ascii_lowercase().as_str() {
            // Le client envoie « /gcreate  nom » (deux espaces) : `trim` les absorbe.
            "gcreate" => Self::Create(name()?),
            "ginvite" => Self::Invite(name()?),
            "guild_kick" | "gkick" => Self::Kick(name()?),
            "guild_leave" | "gleave" => Self::Leave,
            "guild_disband" | "gdestroy" => Self::Destroy,
            "gpromote" => Self::Promote(name()?),
            "gnotice" => Self::Notice(arg.to_string()),
            "gicon" => Self::Icon(arg.parse().ok()?),
            "gjoin" => {
                let mut it = arg.split_whitespace();
                let guild = it.next()?.parse().ok()?;
                let key = match it.next() {
                    Some(k) => Some(k.parse().ok()?),
                    None => None,
                };
                if it.next().is_some() {
                    return None;
                }
                Self::Join { guild, key }
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Message;

    #[test]
    fn server_texts_match_the_client_field_layout() {
        let m = MemberLine { handle: 7, name: "A|b".into(), level: 20, job: 100, class: 7, online: true };
        let fields: Vec<_> = member(&m).split('|').map(String::from).collect();
        // GMEMBER exige 11 jetons (FUN_006f28b0 : `10 < n`).
        assert_eq!(fields, ["GMEMBER", "7", "Ab", "20", "100", "7", "0", "0", "0", "0", "1"]);
        // GINFO exige 9 jetons ; le découpeur du client garde les champs vides.
        let g = info(3, "Les \"Fiers\"", "Ab", "");
        assert_eq!(g.split('|').collect::<Vec<_>>(), ["GINFO", "3", "Les Fiers", "Ab", "0", "", "0", "0", ""]);
        assert_eq!(invite("Ab", "Fiers", 3, 99), "INVITE|Ab|Fiers|3|99");
        assert_eq!(kick("Fiers", "Cd").split('|').nth(2), Some("Cd"));
        let chat = system(destroy("Fiers"));
        let back = ScChat::from_packet(&chat.to_packet()).unwrap();
        assert_eq!((back.sender.as_str(), back.chat_type, back.message.as_str()), ("@GUILD", 110, "DESTROY|Fiers"));
    }

    #[test]
    fn client_commands_are_recognised() {
        assert_eq!(Command::parse("/gcreate  Les Fiers"), Some(Command::Create("Les Fiers".into())));
        assert_eq!(Command::parse("/ginvite Rtwo"), Some(Command::Invite("Rtwo".into())));
        assert_eq!(Command::parse("/gjoin 3 99"), Some(Command::Join { guild: 3, key: Some(99) }));
        assert_eq!(Command::parse("/gjoin 3"), Some(Command::Join { guild: 3, key: None }));
        assert_eq!(Command::parse("/guild_kick Rtwo"), Some(Command::Kick("Rtwo".into())));
        assert_eq!(Command::parse("/guild_disband"), Some(Command::Destroy));
        assert_eq!(Command::parse("/gdestroy"), Some(Command::Destroy));
        assert_eq!(Command::parse("/guild_leave"), Some(Command::Leave));
        assert_eq!(Command::parse("/gpromote Rtwo"), Some(Command::Promote("Rtwo".into())));
        assert_eq!(Command::parse("/gnotice Bonjour à tous"), Some(Command::Notice("Bonjour à tous".into())));
        assert_eq!(Command::parse("/gnotice"), Some(Command::Notice(String::new())));
        assert_eq!(Command::parse("/gicon 3"), Some(Command::Icon(3)));
        for bad in ["/gcreate", "/ginvite", "/gjoin", "/gjoin x", "/gjoin 1 2 3", "/gicon", "/pcreate A", "/gps", "bonjour"] {
            assert_eq!(Command::parse(bad), None, "{bad}");
        }
        assert!(valid_name("Les Fiers") && !valid_name("") && !valid_name("a|b") && !valid_name("a\"b"));
        assert!(!valid_name(&"x".repeat(25)) && valid_name(&"x".repeat(24)));
        assert!(valid_notice("") && !valid_notice(&"x".repeat(129)));
    }
}
