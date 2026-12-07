//! Guildes (docs/re/guild_protocol.md). Le client SFrame les pilote par le chat : commandes
//! `/gcreate`, `/ginvite`, `/gjoin`… et messages `@GUILD` de type 110.
//!
//! Comme dans AzerothCore, une guilde est attachée aux personnages (guid), survit à la
//! déconnexion et vit dans `guild` / `guild_member` / `guild_rank`.

use std::collections::HashMap;

use anyhow::Result;
use rz_database::guilds::{self as db_guilds, StoredGuild};
use rz_database::sqlx::MySqlPool;
use rz_proto::guild_text::{self as text, error, Command, MemberLine, LEADER_CLASS};
use rz_proto::msg::{chat_type, ScChat};
use rz_proto::Message;

use crate::session::Session;
use crate::world::World;

pub const INVITE_SECONDS: u64 = 60;
/// Limite du serveur ; le client a une erreur `ERROR_MAX` mais ne donne pas la valeur.
pub const MAX_MEMBERS: usize = 100;
/// Rang du chef ; les autres rangs vont de 1 à 6 (classe du client = 7 − rang).
pub const LEADER_RANK: u8 = 0;
/// Rang de l'ancien chef après une passation (officier, comme dans AzerothCore).
pub const OFFICER_RANK: u8 = 1;
/// Rang d'un nouveau membre : le plus bas, comme dans AzerothCore.
pub const MEMBER_RANK: u8 = db_guilds::RANKS - 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub guid: u32,
    pub name: String,
    pub level: i32,
    pub job: i32,
    pub rank: u8,
}

impl Member {
    pub fn class(&self) -> i32 {
        LEADER_CLASS - i32::from(self.rank.min(db_guilds::RANKS - 1))
    }
}

#[derive(Clone, Debug)]
pub struct Guild {
    pub id: u32,
    pub name: String,
    /// Guid du chef.
    pub leader: u32,
    pub members: Vec<Member>,
    pub notice: String,
}

impl Guild {
    pub fn leader_name(&self) -> &str {
        self.members.iter().find(|m| m.guid == self.leader).map_or("", |m| m.name.as_str())
    }

    fn named(&self, name: &str) -> Option<&Member> {
        self.members.iter().find(|m| m.name.eq_ignore_ascii_case(name))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invitation {
    pub guild: u32,
    /// Clé renvoyée par `/gjoin id clé`.
    pub key: u32,
    pub inviter: u32,
    pub expires: u64,
}

/// Écriture en base à reporter après l'action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Store {
    Create { id: u32, name: String, leader: u32, created: u32 },
    Join { id: u32, member: u32, rank: u8 },
    Leave { member: u32 },
    Rank { member: u32, rank: u8 },
    Leader { id: u32, leader: u32 },
    Notice { id: u32, text: String },
    Delete { id: u32 },
}

/// Refus : texte pour le joueur, et code d'erreur affiché par le client quand il en a un.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub why: &'static str,
    pub code: Option<&'static str>,
}

impl From<&'static str> for Refusal {
    fn from(why: &'static str) -> Self {
        Self { why, code: None }
    }
}

const fn refuse(why: &'static str, code: &'static str) -> Refusal {
    Refusal { why, code: Some(code) }
}

type Outcome<T> = std::result::Result<T, Refusal>;

/// Action demandée par un joueur, depuis le client SFrame ou la commande `.guild`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Create(String),
    Invite(String),
    /// `/gjoin id clé` (accepter) ou `/gjoin id` (refuser).
    Respond { guild: u32, key: Option<u32> },
    Accept,
    Decline,
    Leave,
    Kick(String),
    Promote(String),
    Disband,
    Notice(String),
    /// `/gicon id` : pas d'icône de guilde côté serveur, la demande est ignorée.
    Icon,
}

impl From<Command> for Action {
    fn from(c: Command) -> Self {
        match c {
            Command::Create(n) => Self::Create(n),
            Command::Invite(n) => Self::Invite(n),
            Command::Join { guild, key } => Self::Respond { guild, key },
            Command::Kick(n) => Self::Kick(n),
            Command::Leave => Self::Leave,
            Command::Destroy => Self::Disband,
            Command::Promote(n) => Self::Promote(n),
            Command::Notice(t) => Self::Notice(t),
            Command::Icon(_) => Self::Icon,
        }
    }
}

impl Action {
    pub const USAGE: &'static str =
        "Usage : .guild create <nom> | invite <joueur> | accept | decline | leave | kick <joueur> | leader <joueur> | notice <texte> | disband";

    /// Arguments de la commande `.guild`.
    pub fn from_args(args: &[&str]) -> Option<Self> {
        let one = || (args.len() == 2).then(|| args[1].to_string());
        Some(match (*args.first()?, args.len()) {
            ("create", n) if n >= 2 => Self::Create(args[1..].join(" ")),
            ("invite", _) => Self::Invite(one()?),
            ("accept", 1) => Self::Accept,
            ("decline", 1) => Self::Decline,
            ("leave", 1) => Self::Leave,
            ("disband", 1) => Self::Disband,
            ("kick", _) => Self::Kick(one()?),
            ("leader", _) => Self::Promote(one()?),
            ("notice", _) => Self::Notice(args[1..].join(" ")),
            _ => return None,
        })
    }
}

/// Départ d'un membre.
#[derive(Clone, Debug)]
pub struct Departure {
    pub id: u32,
    pub guild: String,
    pub member: Member,
}

#[derive(Default)]
pub struct Guilds {
    guilds: HashMap<u32, Guild>,
    /// Guid du personnage → guilde.
    membership: HashMap<u32, u32>,
    /// Guid de l'invité → invitation.
    invites: HashMap<u32, Invitation>,
    next_id: u32,
}

impl Guilds {
    /// Guildes enregistrées. Un chef disparu est remplacé par le membre de meilleur rang.
    pub fn load(&mut self, stored: Vec<StoredGuild>, max_id: u32) {
        self.next_id = self.next_id.max(max_id);
        for g in stored {
            self.next_id = self.next_id.max(g.id);
            let mut members: Vec<Member> = g
                .members
                .into_iter()
                .filter(|m| !self.membership.contains_key(&m.guid))
                .map(|m| Member { guid: m.guid, name: m.name, level: i32::from(m.level), job: 0, rank: m.rank })
                .collect();
            if members.is_empty() {
                continue;
            }
            let leader = if members.iter().any(|m| m.guid == g.leader) {
                g.leader
            } else {
                members.iter().min_by_key(|m| m.rank).unwrap().guid
            };
            for m in &mut members {
                m.rank = if m.guid == leader { LEADER_RANK } else { m.rank.max(OFFICER_RANK) };
                self.membership.insert(m.guid, g.id);
            }
            self.guilds.insert(g.id, Guild { id: g.id, name: g.name, leader, members, notice: g.notice });
        }
    }

    pub fn guild(&self, guid: u32) -> Option<&Guild> {
        self.guilds.get(self.membership.get(&guid)?)
    }

    /// Identifiant de guilde d'un personnage, 0 sans guilde (bloc ENTER, TS_SC_LOGIN_RESULT).
    pub fn id_of(&self, guid: u32) -> u32 {
        self.membership.get(&guid).copied().unwrap_or(0)
    }

    pub fn by_id(&self, id: u32) -> Option<&Guild> {
        self.guilds.get(&id)
    }

    fn guild_mut(&mut self, guid: u32) -> Option<&mut Guild> {
        let id = *self.membership.get(&guid)?;
        self.guilds.get_mut(&id)
    }

    #[cfg(test)]
    pub fn invitation(&self, target: u32, now: u64) -> Option<&Invitation> {
        self.invites.get(&target).filter(|i| i.expires > now)
    }

    fn expire(&mut self, now: u64) {
        self.invites.retain(|_, i| i.expires > now);
    }

    fn led_by(&self, actor: u32) -> Outcome<u32> {
        let g = self.guild(actor).ok_or("Vous n'êtes pas dans une guilde.")?;
        if g.leader != actor {
            return Err(refuse("Seul le chef de guilde peut effectuer cette action.", error::PERMISSION));
        }
        Ok(g.id)
    }

    pub fn create(&mut self, actor: Member, name: &str, created: u32) -> Outcome<(u32, Vec<Store>)> {
        if self.guild(actor.guid).is_some() {
            return Err(refuse("Vous êtes déjà dans une guilde.", error::ALREADY_MEMBER));
        }
        if !text::valid_name(name) {
            return Err(refuse("Nom de guilde invalide (1 à 24 caractères, sans « | » ni guillemets).", error::INVALID_NAME));
        }
        if self.guilds.values().any(|g| g.name.eq_ignore_ascii_case(name)) {
            return Err(refuse("Ce nom de guilde est déjà pris.", error::ALREADY_EXIST));
        }
        // Le client lit l'identifiant avec atoi : il doit rester un i32 positif.
        let id = self.next_id.checked_add(1).filter(|i| *i <= i32::MAX as u32).ok_or("Identifiants de guilde épuisés.")?;
        self.next_id = id;
        self.invites.remove(&actor.guid);
        let leader = actor.guid;
        self.membership.insert(leader, id);
        let member = Member { rank: LEADER_RANK, ..actor };
        self.guilds.insert(id, Guild { id, name: name.to_string(), leader, members: vec![member], notice: String::new() });
        Ok((id, vec![Store::Create { id, name: name.to_string(), leader, created }]))
    }

    pub fn invite(&mut self, actor: u32, target: u32, now: u64, key: u32) -> Outcome<Invitation> {
        self.expire(now);
        let id = self.led_by(actor)?;
        if actor == target {
            return Err("Vous ne pouvez pas vous inviter.".into());
        }
        if self.guilds[&id].members.len() >= MAX_MEMBERS {
            return Err(refuse("La guilde est complète.", error::MAX));
        }
        if self.guild(target).is_some() {
            return Err(refuse("Ce joueur est déjà dans une guilde.", error::TARGET_ANOTHER));
        }
        if self.invites.get(&target).is_some_and(|i| i.guild != id) {
            return Err("Ce joueur a déjà une invitation en attente.".into());
        }
        let invitation = Invitation { guild: id, key, inviter: actor, expires: now + INVITE_SECONDS };
        self.invites.insert(target, invitation.clone());
        Ok(invitation)
    }

    /// Refus : renvoie l'inviteur.
    pub fn decline(&mut self, target: u32, guild: Option<u32>) -> Outcome<u32> {
        match self.invites.get(&target) {
            Some(i) if guild.is_none_or(|g| g == i.guild) => Ok(self.invites.remove(&target).unwrap().inviter),
            _ => Err("Aucune invitation de guilde en attente.".into()),
        }
    }

    /// Acceptation. `key` est vérifiée quand le client la fournit (`/gjoin id clé`) ; une
    /// mauvaise clé laisse l'invitation en place.
    pub fn join(&mut self, target: Member, guild: Option<u32>, key: Option<u32>, now: u64) -> Outcome<(u32, Vec<Store>)> {
        let i = self.invites.get(&target.guid).ok_or("Aucune invitation de guilde en attente.")?;
        if guild.is_some_and(|g| g != i.guild) || key.is_some_and(|k| k != i.key) {
            return Err(refuse("Invitation inconnue.", error::INVALID_GUILD));
        }
        let i = self.invites.remove(&target.guid).unwrap();
        if i.expires <= now {
            return Err("L'invitation a expiré.".into());
        }
        if self.guild(target.guid).is_some() {
            return Err(refuse("Vous êtes déjà dans une guilde.", error::ALREADY_MEMBER));
        }
        let g = self.guilds.get_mut(&i.guild).ok_or(refuse("Cette guilde n'existe plus.", error::INVALID_GUILD))?;
        if g.members.len() >= MAX_MEMBERS {
            return Err(refuse("La guilde est complète.", error::MAX));
        }
        let member = target.guid;
        g.members.push(Member { rank: MEMBER_RANK, ..target });
        self.membership.insert(member, i.guild);
        Ok((i.guild, vec![Store::Join { id: i.guild, member, rank: MEMBER_RANK }]))
    }

    /// Départ d'un membre. Comme dans AzerothCore, le chef ne peut pas partir : il passe la main
    /// ou dissout la guilde.
    pub fn leave(&mut self, member: u32) -> Outcome<Departure> {
        let g = self.guild(member).ok_or("Vous n'êtes pas dans une guilde.")?;
        if g.leader == member {
            return Err(refuse("Le chef doit d'abord céder sa place (/gpromote) ou dissoudre la guilde.", error::PERMISSION));
        }
        Ok(self.remove(member))
    }

    fn remove(&mut self, member: u32) -> Departure {
        let id = self.membership.remove(&member).unwrap();
        self.invites.retain(|_, i| i.inviter != member);
        let g = self.guilds.get_mut(&id).unwrap();
        let pos = g.members.iter().position(|m| m.guid == member).unwrap();
        let m = g.members.remove(pos);
        Departure { id, guild: g.name.clone(), member: m }
    }

    /// Exclusion par le chef, en ligne ou non.
    pub fn kick(&mut self, actor: u32, name: &str) -> Outcome<Departure> {
        self.led_by(actor)?;
        let m = self.guild(actor).unwrap().named(name).cloned().ok_or("Ce joueur n'est pas dans votre guilde.")?;
        if m.guid == actor {
            return Err("Utilisez la dissolution pour quitter votre propre guilde.".into());
        }
        Ok(self.remove(m.guid))
    }

    /// Passation : le nouveau chef prend le rang 0, l'ancien devient officier.
    pub fn promote(&mut self, actor: u32, name: &str) -> Outcome<(u32, Vec<Store>)> {
        let id = self.led_by(actor)?;
        let leader = self.guilds[&id].named(name).ok_or("Ce joueur n'est pas dans votre guilde.")?.guid;
        if leader == actor {
            return Err("Vous êtes déjà le chef de guilde.".into());
        }
        let g = self.guilds.get_mut(&id).unwrap();
        g.leader = leader;
        for m in &mut g.members {
            if m.guid == leader {
                m.rank = LEADER_RANK;
            } else if m.guid == actor {
                m.rank = OFFICER_RANK;
            }
        }
        self.invites.retain(|_, i| i.inviter != actor);
        Ok((
            id,
            vec![
                Store::Leader { id, leader },
                Store::Rank { member: leader, rank: LEADER_RANK },
                Store::Rank { member: actor, rank: OFFICER_RANK },
            ],
        ))
    }

    pub fn disband(&mut self, actor: u32) -> Outcome<Guild> {
        let id = self.led_by(actor)?;
        let g = self.guilds.remove(&id).unwrap();
        for m in &g.members {
            self.membership.remove(&m.guid);
        }
        self.invites.retain(|_, i| i.guild != id);
        Ok(g)
    }

    pub fn set_notice(&mut self, actor: u32, notice: &str) -> Outcome<u32> {
        let id = self.led_by(actor)?;
        if !text::valid_notice(notice) {
            return Err("Annonce trop longue (128 caractères au plus).".into());
        }
        self.guilds.get_mut(&id).unwrap().notice = notice.to_string();
        Ok(id)
    }

    /// Déconnexion : les invitations tombent, l'appartenance reste.
    pub fn forget_invites(&mut self, guid: u32) {
        self.invites.retain(|target, i| *target != guid && i.inviter != guid);
    }

    /// Personnage supprimé : il quitte sa guilde ; un chef cède sa place au membre de meilleur
    /// rang, et la guilde disparaît avec son dernier membre.
    pub fn forget(&mut self, guid: u32) -> Option<(Departure, Option<Member>, Vec<Store>)> {
        self.forget_invites(guid);
        self.membership.get(&guid)?;
        let d = self.remove(guid);
        let g = self.guilds.get_mut(&d.id).unwrap();
        let mut stores = vec![Store::Leave { member: guid }];
        if g.members.is_empty() {
            self.guilds.remove(&d.id);
            self.invites.retain(|_, i| i.guild != d.id);
            return Some((d.clone(), None, vec![Store::Delete { id: d.id }]));
        }
        let mut heir = None;
        if g.leader == guid {
            let m = g.members.iter_mut().min_by_key(|m| m.rank).unwrap();
            m.rank = LEADER_RANK;
            g.leader = m.guid;
            stores.push(Store::Leader { id: d.id, leader: m.guid });
            stores.push(Store::Rank { member: m.guid, rank: LEADER_RANK });
            heir = Some(m.clone());
        }
        Some((d, heir, stores))
    }
}

fn unix_now() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32)
}

impl World {
    fn guild_player(&self, guid: u32) -> Option<&crate::world::PlayerEntity> {
        self.players.values().find(|p| p.guid == guid)
    }

    fn guild_member_of(&self, handle: u32) -> Option<Member> {
        let p = self.players.get(&handle)?;
        Some(Member { guid: p.guid, name: p.name.clone(), level: p.enter.creature.level, job: i32::from(p.enter.job_id), rank: MEMBER_RANK })
    }

    fn guild_line(&self, m: &Member) -> MemberLine {
        match self.guild_player(m.guid) {
            Some(p) => MemberLine {
                handle: p.handle,
                name: p.name.clone(),
                level: p.enter.creature.level,
                job: i32::from(p.enter.job_id),
                class: m.class(),
                online: true,
            },
            None => MemberLine { name: m.name.clone(), level: m.level, job: m.job, class: m.class(), ..Default::default() },
        }
    }

    /// Message `@GUILD` pour un membre en ligne.
    fn guild_say(&self, guid: u32, line: &str) {
        if let Some(p) = self.guild_player(guid) {
            let _ = p.tx.send(text::system(line.to_string()).to_packet());
        }
    }

    fn guild_tell(&self, id: u32, line: &str, except: Option<u32>) {
        let Some(g) = self.guilds.by_id(id) else { return };
        for m in g.members.iter().filter(|m| Some(m.guid) != except) {
            self.guild_say(m.guid, line);
        }
    }

    /// GMEMBER d'un membre, à toute la guilde.
    fn guild_tell_member(&self, id: u32, guid: u32) {
        let Some(m) = self.guilds.by_id(id).and_then(|g| g.members.iter().find(|m| m.guid == guid)) else { return };
        let line = text::member(&self.guild_line(m));
        self.guild_tell(id, &line, None);
    }

    /// État complet pour un membre : GINFO puis un GMEMBER par membre.
    fn guild_snapshot(&self, guid: u32) {
        let Some(g) = self.guilds.guild(guid) else { return };
        self.guild_say(guid, &text::info(g.id, &g.name, g.leader_name(), &g.notice));
        for m in &g.members {
            self.guild_say(guid, &text::member(&self.guild_line(m)));
        }
    }

    /// Identifiant de guilde du bloc ENTER ; les autres joueurs le voient à leur prochaine
    /// rencontre avec ce personnage.
    fn set_guild_id(&mut self, guid: u32, id: u32) {
        if let Some(p) = self.players.values_mut().find(|p| p.guid == guid) {
            p.enter.guild_id = id;
        }
    }

    /// Action de guilde d'un joueur ; renvoie les écritures à faire en base.
    pub fn guild_action(&mut self, actor: u32, action: Action) -> Vec<Store> {
        let Some(me) = self.guild_member_of(actor) else { return Vec::new() };
        let guid = me.guid;
        self.try_guild_action(actor, me, action).unwrap_or_else(|r| {
            if let Some(code) = r.code {
                self.guild_say(guid, code);
            }
            self.notify(actor, r.why);
            Vec::new()
        })
    }

    fn try_guild_action(&mut self, actor: u32, me: Member, action: Action) -> Outcome<Vec<Store>> {
        let now = self.uptime_secs();
        let guid = me.guid;
        match action {
            Action::Icon => Ok(Vec::new()),
            Action::Create(name) => {
                let name = name.trim().to_string();
                let (id, stores) = self.guilds.create(me, &name, unix_now())?;
                self.set_guild_id(guid, id);
                self.guild_say(guid, &text::create(&name));
                self.guild_snapshot(guid);
                self.notify(actor, &format!("Guilde « {name} » créée."));
                Ok(stores)
            }
            Action::Invite(name) => {
                let target = self.find_by_name(&name).map(|p| (p.guid, p.handle)).ok_or("Ce joueur n'est pas connecté.")?;
                let key = rand::random::<u32>() % (i32::MAX as u32) + 1;
                let i = self.guilds.invite(guid, target.0, now, key)?;
                let guild = self.guilds.by_id(i.guild).unwrap().name.clone();
                self.guild_say(target.0, &text::invite(&me.name, &guild, i.guild, i.key));
                self.notify(target.1, &format!("{} vous invite dans la guilde « {guild} » (.guild accept / decline).", me.name));
                self.notify(actor, &format!("Invitation de guilde envoyée à {name}."));
                Ok(Vec::new())
            }
            Action::Respond { guild, key: None } => self.guild_decline(&me, Some(guild)),
            Action::Decline => self.guild_decline(&me, None),
            Action::Respond { guild, key: Some(key) } => self.guild_join(me, Some(guild), Some(key), now),
            Action::Accept => self.guild_join(me, None, None, now),
            Action::Leave => {
                let d = self.guilds.leave(guid)?;
                self.guild_departed(&d, &text::leave(&d.member.name));
                Ok(vec![Store::Leave { member: guid }])
            }
            Action::Kick(name) => {
                let d = self.guilds.kick(guid, &name)?;
                if let Some(h) = self.guild_player(d.member.guid).map(|p| p.handle) {
                    self.notify(h, "Vous avez été exclu de la guilde.");
                }
                self.guild_departed(&d, &text::kick(&d.guild, &d.member.name));
                Ok(vec![Store::Leave { member: d.member.guid }])
            }
            Action::Promote(name) => {
                let (id, stores) = self.guilds.promote(guid, &name)?;
                let g = self.guilds.by_id(id).unwrap();
                let (line, leader) = (text::promote(&g.name, g.leader_name()), g.leader);
                self.guild_tell(id, &line, None);
                self.guild_tell_member(id, leader);
                self.guild_tell_member(id, guid);
                Ok(stores)
            }
            Action::Disband => {
                let g = self.guilds.disband(guid)?;
                for m in &g.members {
                    self.guild_say(m.guid, &text::destroy(&g.name));
                    self.set_guild_id(m.guid, 0);
                    if let Some(h) = self.guild_player(m.guid).map(|p| p.handle) {
                        self.notify(h, "La guilde est dissoute.");
                    }
                }
                Ok(vec![Store::Delete { id: g.id }])
            }
            Action::Notice(notice) => {
                let notice = notice.trim().to_string();
                let id = self.guilds.set_notice(guid, &notice)?;
                self.guild_tell(id, &text::notice(&notice), None);
                Ok(vec![Store::Notice { id, text: notice }])
            }
        }
    }

    fn guild_decline(&mut self, me: &Member, guild: Option<u32>) -> Outcome<Vec<Store>> {
        let inviter = self.guilds.decline(me.guid, guild)?;
        if let Some(h) = self.guild_player(inviter).map(|p| p.handle) {
            self.notify(h, &format!("{} a refusé votre invitation de guilde.", me.name));
        }
        Ok(Vec::new())
    }

    fn guild_join(&mut self, me: Member, guild: Option<u32>, key: Option<u32>, now: u64) -> Outcome<Vec<Store>> {
        let (guid, name) = (me.guid, me.name.clone());
        let (id, stores) = self.guilds.join(me, guild, key, now)?;
        self.set_guild_id(guid, id);
        let g = self.guilds.by_id(id).unwrap();
        self.guild_say(guid, &text::join(&g.name));
        self.guild_snapshot(guid);
        self.guild_tell(id, &text::new_member(&name), Some(guid));
        let line = text::member(&self.guild_line(g.members.iter().find(|m| m.guid == guid).unwrap()));
        self.guild_tell(id, &line, Some(guid));
        Ok(stores)
    }

    /// Départ (LEAVE ou KICK) : le partant reçoit le même message, qui vide sa guilde côté client.
    fn guild_departed(&mut self, d: &Departure, line: &str) {
        self.guild_say(d.member.guid, line);
        self.guild_tell(d.id, line, None);
        self.set_guild_id(d.member.guid, 0);
    }

    /// Entrée en jeu : état complet pour le joueur, LOGIN et GMEMBER pour les autres.
    pub(crate) fn guild_login(&mut self, handle: u32) {
        let Some(me) = self.guild_member_of(handle) else { return };
        let Some(g) = self.guilds.guild_mut(me.guid) else { return };
        if let Some(m) = g.members.iter_mut().find(|m| m.guid == me.guid) {
            (m.name, m.level, m.job) = (me.name.clone(), me.level, me.job);
        }
        let (id, line) = (g.id, text::login(&g.name, &me.name));
        self.set_guild_id(me.guid, id);
        self.guild_snapshot(me.guid);
        self.guild_tell(id, &line, Some(me.guid));
        let m = self.guilds.by_id(id).unwrap().members.iter().find(|m| m.guid == me.guid).cloned().unwrap();
        self.guild_tell(id, &text::member(&self.guild_line(&m)), Some(me.guid));
    }

    /// Sortie du monde : le membre reste dans sa guilde, hors ligne. Appelé après le retrait du
    /// joueur, donc son GMEMBER part avec un handle 0.
    pub(crate) fn guild_logout(&mut self, guid: u32, name: &str) {
        self.guilds.forget_invites(guid);
        let Some(id) = self.guilds.guild(guid).map(|g| g.id) else { return };
        self.guild_tell(id, &text::logout(name), Some(guid));
        self.guild_tell_member(id, guid);
    }

    pub(crate) fn guild_level(&mut self, handle: u32) {
        let Some(me) = self.guild_member_of(handle) else { return };
        let Some(g) = self.guilds.guild_mut(me.guid) else { return };
        if let Some(m) = g.members.iter_mut().find(|m| m.guid == me.guid) {
            m.level = me.level;
        }
        let id = g.id;
        self.guild_tell(id, &text::change_level(&me.name, me.level), None);
    }

    /// Personnage supprimé : il quitte sa guilde (voir `Guilds::forget`).
    pub(crate) fn guild_forget(&mut self, guid: u32) -> Vec<Store> {
        let Some((d, heir, stores)) = self.guilds.forget(guid) else { return Vec::new() };
        if self.guilds.by_id(d.id).is_some() {
            self.guild_tell(d.id, &text::leave(&d.member.name), None);
            if let Some(h) = heir {
                self.guild_tell(d.id, &text::promote(&d.guild, &h.name), None);
                self.guild_tell_member(d.id, h.guid);
            }
        }
        stores
    }

    /// Canal de guilde (TS_CS_CHAT_REQUEST de type 11) : à tous les membres en ligne.
    pub fn guild_chat(&self, actor: u32, message: &str) {
        let Some(p) = self.players.get(&actor) else { return };
        let Some(g) = self.guilds.guild(p.guid) else {
            self.notify(actor, "Vous n'êtes pas dans une guilde.");
            return;
        };
        let packet = ScChat { sender: p.name.clone(), chat_type: chat_type::GUILD, message: message.into() }.to_packet();
        for m in &g.members {
            if let Some(other) = self.guild_player(m.guid) {
                let _ = other.tx.send(packet.clone());
            }
        }
    }
}

/// Reporte les écritures d'une action. Une erreur SQL est journalisée sans annuler l'état en
/// mémoire, qui reste la référence jusqu'au prochain redémarrage.
pub(crate) async fn store(db: &MySqlPool, stores: &[Store]) {
    for s in stores {
        let r = match s {
            Store::Create { id, name, leader, created } => db_guilds::create(db, *id, name, *leader, *created).await,
            Store::Join { id, member, rank } => db_guilds::add_member(db, *id, *member, *rank).await,
            Store::Leave { member } => db_guilds::remove_member(db, *member).await,
            Store::Rank { member, rank } => db_guilds::set_rank(db, *member, *rank).await,
            Store::Leader { id, leader } => db_guilds::set_leader(db, *id, *leader).await,
            Store::Notice { id, text } => db_guilds::set_notice(db, *id, text).await,
            Store::Delete { id } => db_guilds::delete(db, *id).await,
        };
        if let Err(e) = r {
            tracing::warn!("guilde : écriture {s:?} impossible : {e:#}");
        }
    }
}

impl Session {
    /// Action de guilde du joueur, puis écriture en base.
    pub(crate) async fn guild(&mut self, action: Action) -> Result<()> {
        let Some(g) = &self.in_game else { return Ok(()) };
        let stores = self.ctx.world.lock().unwrap().guild_action(g.handle, action);
        store(&self.ctx.chars, &stores).await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(guid: u32) -> Member {
        Member { guid, name: format!("P{guid}"), level: guid as i32, job: 0, rank: MEMBER_RANK }
    }

    #[test]
    fn create_invite_and_join_check_name_key_and_guild() {
        let mut g = Guilds::default();
        assert!(g.invite(1, 2, 0, 7).is_err(), "sans guilde");
        let (id, stores) = g.create(m(1), "Fiers", 1000).unwrap();
        assert_eq!(stores, vec![Store::Create { id, name: "Fiers".into(), leader: 1, created: 1000 }]);
        assert_eq!((g.id_of(1), g.guild(1).unwrap().members[0].rank, g.guild(1).unwrap().members[0].class()), (id, 0, 7));
        assert_eq!(g.create(m(1), "Encore", 0).unwrap_err().code, Some(error::ALREADY_MEMBER));
        assert_eq!(g.create(m(9), "fiers", 0).unwrap_err().code, Some(error::ALREADY_EXIST));
        assert_eq!(g.create(m(9), "a|b", 0).unwrap_err().code, Some(error::INVALID_NAME));
        assert!(g.invite(1, 1, 0, 7).is_err());
        g.invite(1, 2, 0, 7).unwrap();
        assert_eq!(g.join(m(2), Some(id), Some(8), 1).unwrap_err().code, Some(error::INVALID_GUILD));
        assert!(g.invitation(2, 1).is_some_and(|i| i.key == 7), "une mauvaise clé laisse l'invitation");
        assert_eq!(g.join(m(2), Some(id), Some(7), 2).unwrap().1, vec![Store::Join { id, member: 2, rank: MEMBER_RANK }]);
        assert_eq!(g.guild(2).unwrap().members[1].class(), 1);
        // Seul le chef invite ; refus et expiration.
        assert_eq!(g.invite(2, 3, 3, 1).unwrap_err().code, Some(error::PERMISSION));
        g.invite(1, 3, 3, 5).unwrap();
        assert_eq!(g.decline(3, Some(id)).unwrap(), 1);
        g.invite(1, 3, 3, 5).unwrap();
        assert!(g.join(m(3), None, None, 3 + INVITE_SECONDS).is_err());
        assert_eq!(g.invite(1, 2, 4, 1).unwrap_err().code, Some(error::TARGET_ANOTHER));
    }

    #[test]
    fn leader_rules_promotion_kick_and_disband() {
        let mut g = Guilds::default();
        let (id, _) = g.create(m(1), "Fiers", 0).unwrap();
        for t in 2..=3 {
            g.invite(1, t, 0, 1).unwrap();
            g.join(m(t), None, None, 1).unwrap();
        }
        assert!(g.leave(1).is_err(), "le chef ne part pas");
        assert!(g.kick(2, "P3").is_err(), "pas chef");
        assert!(g.promote(1, "P1").is_err());
        let (_, stores) = g.promote(1, "p2").unwrap();
        assert_eq!(stores[0], Store::Leader { id, leader: 2 });
        let ranks: Vec<_> = g.guild(1).unwrap().members.iter().map(|m| (m.guid, m.rank)).collect();
        assert_eq!(ranks, [(1, OFFICER_RANK), (2, LEADER_RANK), (3, MEMBER_RANK)]);
        let d = g.leave(1).unwrap();
        assert_eq!((d.id, d.member.guid, g.id_of(1)), (id, 1, 0));
        let d = g.kick(2, "P3").unwrap();
        assert_eq!(d.member.guid, 3);
        assert!(g.set_notice(2, &"x".repeat(129)).is_err());
        assert_eq!(g.set_notice(2, "Bienvenue"), Ok(id));
        let dis = g.disband(2).unwrap();
        assert_eq!((dis.members.len(), dis.notice.as_str()), (1, "Bienvenue"));
        assert!(g.guild(2).is_none() && g.by_id(id).is_none());
        // Le nom est libéré, les identifiants ne sont pas réutilisés.
        assert!(g.create(m(1), "Fiers", 0).unwrap().0 > id);
    }

    #[test]
    fn deletion_reload_and_capacity() {
        let mut g = Guilds::default();
        let (id, _) = g.create(m(1), "Fiers", 0).unwrap();
        g.invite(1, 2, 0, 1).unwrap();
        g.join(m(2), None, None, 1).unwrap();
        // Chef supprimé : le membre restant hérite.
        let (_, heir, stores) = g.forget(1).unwrap();
        assert_eq!(heir.map(|h| h.guid), Some(2));
        assert!(stores.contains(&Store::Leader { id, leader: 2 }));
        let (_, _, stores) = g.forget(2).unwrap();
        assert_eq!(stores, vec![Store::Delete { id }]);
        assert!(g.forget(2).is_none());
        // Rechargement : chef disparu remplacé par le meilleur rang, identifiants au-delà du maximum.
        let mut q = Guilds::default();
        q.load(
            vec![StoredGuild {
                id: 40,
                name: "Anciens".into(),
                leader: 99,
                notice: "Salut".into(),
                created: 0,
                members: vec![
                    db_guilds::StoredMember { guid: 5, name: "P5".into(), level: 3, rank: 6 },
                    db_guilds::StoredMember { guid: 6, name: "P6".into(), level: 4, rank: 2 },
                ],
            }],
            41,
        );
        let r = q.guild(5).unwrap();
        assert_eq!((r.id, r.leader, r.leader_name(), r.notice.as_str()), (40, 6, "P6", "Salut"));
        assert_eq!(q.create(m(1), "Nouveau", 0).unwrap().0, 42);
        // Capacité.
        let mut c = Guilds::default();
        c.create(m(1), "Pleine", 0).unwrap();
        for t in 2..=MAX_MEMBERS as u32 {
            c.invite(1, t, 0, 1).unwrap();
            c.join(m(t), None, None, 1).unwrap();
        }
        assert_eq!(c.invite(1, 1000, 0, 1).unwrap_err().code, Some(error::MAX));
        assert_eq!(Action::from_args(&["notice", "Bon", "jeu"]), Some(Action::Notice("Bon jeu".into())));
        assert_eq!(Action::from(Command::Join { guild: 3, key: None }), Action::Respond { guild: 3, key: None });
    }
}
