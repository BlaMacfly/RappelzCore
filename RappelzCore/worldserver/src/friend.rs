//! Amis et liste noire (docs/re/friend_protocol.md). Le client SFrame les pilote par le chat :
//! commandes `/add_friend`, `/del_friend`, `/add_denial`, `/del_denial` et messages `@FRIEND`
//! de type 140 (FLIST, FSTATUS, DLIST).
//!
//! Comme dans AzerothCore (`PlayerSocial`), les listes appartiennent au personnage, acceptent
//! des personnages hors ligne, sont limitées à 50 noms chacune et vivent dans
//! `character_social`. Un joueur ignoré ne peut plus chuchoter à celui qui l'ignore.

use std::collections::HashMap;

use anyhow::Result;
use rz_database::social::{self as db_social, StoredContact, FLAG_FRIEND, FLAG_IGNORED};
use rz_database::sqlx::MySqlPool;
use rz_proto::friend_text::{self as text, Command};
use rz_proto::Message;

use crate::session::Session;
use crate::world::World;

/// `SOCIALMGR_FRIEND_LIMIT` d'AzerothCore.
pub const MAX_FRIENDS: usize = 50;
/// `SOCIALMGR_IGNORE_LIMIT` d'AzerothCore.
pub const MAX_IGNORED: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Friend,
    Ignored,
}

impl Kind {
    pub fn flag(self) -> u8 {
        match self {
            Self::Friend => FLAG_FRIEND,
            Self::Ignored => FLAG_IGNORED,
        }
    }

    fn limit(self) -> usize {
        match self {
            Self::Friend => MAX_FRIENDS,
            Self::Ignored => MAX_IGNORED,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contact {
    pub guid: u32,
    pub name: String,
}

#[derive(Clone, Debug, Default)]
struct Lists {
    friends: Vec<Contact>,
    ignored: Vec<Contact>,
}

impl Lists {
    fn list(&self, kind: Kind) -> &Vec<Contact> {
        match kind {
            Kind::Friend => &self.friends,
            Kind::Ignored => &self.ignored,
        }
    }

    fn list_mut(&mut self, kind: Kind) -> &mut Vec<Contact> {
        match kind {
            Kind::Friend => &mut self.friends,
            Kind::Ignored => &mut self.ignored,
        }
    }
}

/// Écriture en base à reporter après l'action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Store {
    Add { owner: u32, other: u32, flag: u8 },
    Remove { owner: u32, other: u32, flag: u8 },
    Forget { guid: u32 },
}

type Outcome<T> = std::result::Result<T, &'static str>;

/// Action demandée par un joueur, depuis le client SFrame ou la commande `.friend`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Add(Kind, String),
    Remove(Kind, String),
    /// Renvoie les deux listes (`.friend list`).
    List,
}

impl From<Command> for Action {
    fn from(c: Command) -> Self {
        match c {
            Command::AddFriend(n) => Self::Add(Kind::Friend, n),
            Command::DelFriend(n) => Self::Remove(Kind::Friend, n),
            Command::AddDenial(n) => Self::Add(Kind::Ignored, n),
            Command::DelDenial(n) => Self::Remove(Kind::Ignored, n),
        }
    }
}

impl Action {
    pub const USAGE: &'static str = "Usage : .friend add <nom> | del <nom> | ignore <nom> | unignore <nom> | list";

    /// Arguments de la commande `.friend`.
    pub fn from_args(args: &[&str]) -> Option<Self> {
        let one = || (args.len() == 2).then(|| args[1].to_string());
        Some(match *args.first()? {
            "add" => Self::Add(Kind::Friend, one()?),
            "del" | "remove" => Self::Remove(Kind::Friend, one()?),
            "ignore" => Self::Add(Kind::Ignored, one()?),
            "unignore" => Self::Remove(Kind::Ignored, one()?),
            "list" if args.len() == 1 => Self::List,
            _ => return None,
        })
    }
}

#[derive(Default)]
pub struct Socials {
    /// Guid du propriétaire → ses deux listes.
    lists: HashMap<u32, Lists>,
}

impl Socials {
    /// Relations enregistrées (`character_social`).
    pub fn load(&mut self, stored: Vec<StoredContact>) {
        self.lists.clear();
        for s in stored {
            let lists = self.lists.entry(s.owner).or_default();
            for kind in [Kind::Friend, Kind::Ignored] {
                if s.flags & kind.flag() != 0 {
                    lists.list_mut(kind).push(Contact { guid: s.guid, name: s.name.clone() });
                }
            }
        }
    }

    pub fn list(&self, owner: u32, kind: Kind) -> &[Contact] {
        self.lists.get(&owner).map_or(&[], |l| l.list(kind).as_slice())
    }

    /// `owner` ignore-t-il `other` ?
    pub fn ignores(&self, owner: u32, other: u32) -> bool {
        self.list(owner, Kind::Ignored).iter().any(|c| c.guid == other)
    }

    /// Propriétaires des listes `kind` qui contiennent `guid`.
    pub fn holders(&self, guid: u32, kind: Kind) -> Vec<u32> {
        let mut v: Vec<u32> =
            self.lists.iter().filter(|(_, l)| l.list(kind).iter().any(|c| c.guid == guid)).map(|(&o, _)| o).collect();
        v.sort_unstable();
        v
    }

    pub fn add(&mut self, owner: u32, kind: Kind, target: Contact) -> Outcome<Store> {
        if target.guid == owner {
            return Err(match kind {
                Kind::Friend => "Vous ne pouvez pas vous ajouter à vos amis.",
                Kind::Ignored => "Vous ne pouvez pas vous ignorer vous-même.",
            });
        }
        let list = self.lists.entry(owner).or_default().list_mut(kind);
        if list.iter().any(|c| c.guid == target.guid) {
            return Err(match kind {
                Kind::Friend => "Ce personnage est déjà dans vos amis.",
                Kind::Ignored => "Ce personnage est déjà dans votre liste noire.",
            });
        }
        if list.len() >= kind.limit() {
            return Err(match kind {
                Kind::Friend => "Votre liste d'amis est pleine.",
                Kind::Ignored => "Votre liste noire est pleine.",
            });
        }
        let other = target.guid;
        list.push(target);
        Ok(Store::Add { owner, other, flag: kind.flag() })
    }

    pub fn remove(&mut self, owner: u32, kind: Kind, name: &str) -> Outcome<(Contact, Store)> {
        let missing = match kind {
            Kind::Friend => "Ce personnage n'est pas dans vos amis.",
            Kind::Ignored => "Ce personnage n'est pas dans votre liste noire.",
        };
        let list = self.lists.get_mut(&owner).ok_or(missing)?.list_mut(kind);
        let i = list.iter().position(|c| c.name.eq_ignore_ascii_case(name)).ok_or(missing)?;
        let c = list.remove(i);
        let store = Store::Remove { owner, other: c.guid, flag: kind.flag() };
        Ok((c, store))
    }

    /// Personnage supprimé : ses listes disparaissent, et il quitte celles des autres.
    /// Renvoie les propriétaires dont une liste a changé.
    pub fn forget(&mut self, guid: u32) -> Vec<u32> {
        self.lists.remove(&guid);
        let mut changed = Vec::new();
        for (&owner, l) in &mut self.lists {
            let before = l.friends.len() + l.ignored.len();
            l.friends.retain(|c| c.guid != guid);
            l.ignored.retain(|c| c.guid != guid);
            if l.friends.len() + l.ignored.len() != before {
                changed.push(owner);
            }
        }
        changed.sort_unstable();
        changed
    }
}

impl World {
    fn friend_player(&self, guid: u32) -> Option<&crate::world::PlayerEntity> {
        self.players.values().find(|p| p.guid == guid)
    }

    /// Message `@FRIEND` pour un personnage en ligne.
    fn friend_say(&self, guid: u32, line: &str) {
        if let Some(p) = self.friend_player(guid) {
            let _ = p.tx.send(text::system(line.to_string()).to_packet());
        }
    }

    fn friend_send_list(&self, guid: u32, kind: Kind) {
        let list = self.socials.list(guid, kind);
        let line = match kind {
            Kind::Friend => text::flist(list.iter().map(|c| (c.name.as_str(), self.friend_player(c.guid).is_some()))),
            Kind::Ignored => text::dlist(list.iter().map(|c| c.name.as_str())),
        };
        self.friend_say(guid, &line);
    }

    /// Action d'amis d'un joueur. `target` est le personnage déjà trouvé par son nom pour un
    /// ajout (`None` = introuvable). Renvoie les écritures à faire en base.
    pub fn friend_action(&mut self, actor: u32, action: Action, target: Option<(u32, String)>) -> Vec<Store> {
        let Some(guid) = self.players.get(&actor).map(|p| p.guid) else { return Vec::new() };
        match self.try_friend_action(guid, action, target) {
            Ok((stores, done)) => {
                if !done.is_empty() {
                    self.notify(actor, &done);
                }
                stores
            }
            Err(why) => {
                self.notify(actor, why);
                Vec::new()
            }
        }
    }

    fn try_friend_action(&mut self, guid: u32, action: Action, target: Option<(u32, String)>) -> Outcome<(Vec<Store>, String)> {
        match action {
            Action::List => {
                self.friend_send_list(guid, Kind::Friend);
                self.friend_send_list(guid, Kind::Ignored);
                let names = |k| self.socials.list(guid, k).iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ");
                Ok((Vec::new(), format!("Amis : {} ; liste noire : {}", names(Kind::Friend), names(Kind::Ignored))))
            }
            Action::Add(kind, _) => {
                let (other, name) = target.ok_or("Personnage introuvable.")?;
                let store = self.socials.add(guid, kind, Contact { guid: other, name: name.clone() })?;
                self.friend_send_list(guid, kind);
                let done = match kind {
                    Kind::Friend => format!("{name} est ajouté à vos amis."),
                    Kind::Ignored => format!("{name} est ajouté à votre liste noire."),
                };
                Ok((vec![store], done))
            }
            Action::Remove(kind, name) => {
                let (c, store) = self.socials.remove(guid, kind, &name)?;
                self.friend_send_list(guid, kind);
                let done = match kind {
                    Kind::Friend => format!("{} est retiré de vos amis.", c.name),
                    Kind::Ignored => format!("{} est retiré de votre liste noire.", c.name),
                };
                Ok((vec![store], done))
            }
        }
    }

    /// Entrée en jeu : listes complètes pour le joueur, FSTATUS en ligne pour ceux qui l'ont
    /// en ami.
    pub(crate) fn friend_login(&mut self, handle: u32) {
        let Some((guid, name)) = self.players.get(&handle).map(|p| (p.guid, p.name.clone())) else { return };
        self.friend_send_list(guid, Kind::Friend);
        self.friend_send_list(guid, Kind::Ignored);
        let line = text::fstatus(&name, true);
        for owner in self.socials.holders(guid, Kind::Friend) {
            self.friend_say(owner, &line);
        }
    }

    /// Sortie du monde, après le retrait du joueur : FSTATUS hors ligne à ceux qui l'ont en ami.
    pub(crate) fn friend_logout(&mut self, guid: u32, name: &str) {
        let line = text::fstatus(name, false);
        for owner in self.socials.holders(guid, Kind::Friend) {
            self.friend_say(owner, &line);
        }
    }

    /// Personnage supprimé : il disparaît des listes des autres, qui reçoivent les nouvelles.
    pub(crate) fn friend_forget(&mut self, guid: u32) -> Vec<Store> {
        for owner in self.socials.forget(guid) {
            self.friend_send_list(owner, Kind::Friend);
            self.friend_send_list(owner, Kind::Ignored);
        }
        vec![Store::Forget { guid }]
    }

    /// `owner` ignore-t-il `other` ? (chuchotements refusés)
    pub fn friend_ignores(&self, owner: u32, other: u32) -> bool {
        self.socials.ignores(owner, other)
    }
}

/// Reporte les écritures d'une action. Une erreur SQL est journalisée sans annuler l'état en
/// mémoire, qui reste la référence jusqu'au prochain redémarrage.
pub(crate) async fn store(db: &MySqlPool, stores: &[Store]) {
    for s in stores {
        let r = match s {
            Store::Add { owner, other, flag } => db_social::add_flag(db, *owner, *other, *flag).await,
            Store::Remove { owner, other, flag } => db_social::remove_flag(db, *owner, *other, *flag).await,
            Store::Forget { guid } => db_social::forget(db, *guid).await,
        };
        if let Err(e) = r {
            tracing::warn!("amis : écriture {s:?} impossible : {e:#}");
        }
    }
}

/// Nom avec une majuscule initiale et le reste en minuscules, comme `normalizePlayerName`
/// d'AzerothCore.
fn normalized(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars.flat_map(char::to_lowercase)).collect())
}

impl Session {
    /// Action d'amis du joueur, puis écriture en base. Pour un ajout, le nom est cherché parmi
    /// les joueurs en ligne (casse ignorée), puis en base : nom tel quel, puis normalisé.
    pub(crate) async fn friend(&mut self, action: Action) -> Result<()> {
        let Some(g) = &self.in_game else { return Ok(()) };
        let handle = g.handle;
        let target = match &action {
            Action::Add(_, name) => {
                let online = self.ctx.world.lock().unwrap().find_by_name(name).map(|p| (p.guid, p.name.clone()));
                match online {
                    Some(t) => Some(t),
                    None => {
                        let mut found = None;
                        for candidate in [name.clone(), normalized(name)] {
                            match db_social::find_character(&self.ctx.chars, &candidate).await {
                                Ok(Some(t)) => {
                                    found = Some(t);
                                    break;
                                }
                                Ok(None) => {}
                                Err(e) => {
                                    tracing::warn!("amis : recherche de {candidate} impossible : {e:#}");
                                    break;
                                }
                            }
                        }
                        found
                    }
                }
            }
            _ => None,
        };
        let stores = self.ctx.world.lock().unwrap().friend_action(handle, action, target);
        store(&self.ctx.chars, &stores).await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(guid: u32) -> Contact {
        Contact { guid, name: format!("P{guid}") }
    }

    #[test]
    fn lists_follow_azerothcore_rules() {
        let mut s = Socials::default();
        assert!(s.add(1, Kind::Friend, c(1)).is_err());
        assert_eq!(s.add(1, Kind::Friend, c(2)), Ok(Store::Add { owner: 1, other: 2, flag: FLAG_FRIEND }));
        assert!(s.add(1, Kind::Friend, c(2)).is_err());
        // Ami et ignoré sont deux drapeaux indépendants, comme dans AzerothCore.
        assert_eq!(s.add(1, Kind::Ignored, c(2)), Ok(Store::Add { owner: 1, other: 2, flag: FLAG_IGNORED }));
        assert!(s.ignores(1, 2) && !s.ignores(2, 1));
        assert_eq!(s.holders(2, Kind::Friend), [1]);
        let (gone, store) = s.remove(1, Kind::Friend, "p2").unwrap();
        assert_eq!((gone.guid, store), (2, Store::Remove { owner: 1, other: 2, flag: FLAG_FRIEND }));
        assert!(s.remove(1, Kind::Friend, "P2").is_err() && s.ignores(1, 2));
        for g in 10..10 + MAX_FRIENDS as u32 {
            s.add(1, Kind::Friend, c(g)).unwrap();
        }
        assert_eq!(s.add(1, Kind::Friend, c(99)), Err("Votre liste d'amis est pleine."));
    }

    #[test]
    fn reload_and_deletion() {
        let mut s = Socials::default();
        let row = |owner, guid, flags| StoredContact { owner, guid, name: format!("P{guid}"), flags };
        s.load(vec![row(1, 2, FLAG_FRIEND | FLAG_IGNORED), row(1, 3, FLAG_FRIEND), row(3, 2, FLAG_IGNORED)]);
        assert_eq!(s.list(1, Kind::Friend), [c(2), c(3)]);
        assert_eq!(s.list(1, Kind::Ignored), [c(2)]);
        assert_eq!(s.forget(2), [1, 3]);
        assert_eq!(s.list(1, Kind::Friend), [c(3)]);
        assert!(s.list(3, Kind::Ignored).is_empty() && s.list(2, Kind::Friend).is_empty());
        assert_eq!(Action::from_args(&["ignore", "Rtwo"]), Some(Action::Add(Kind::Ignored, "Rtwo".into())));
        assert_eq!(Action::from_args(&["list"]), Some(Action::List));
        assert_eq!(Action::from_args(&["add"]), None);
        assert_eq!((normalized("rTWO"), normalized("")), ("Rtwo".to_string(), String::new()));
    }
}
