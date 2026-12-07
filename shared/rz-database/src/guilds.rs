//! Guildes dans les tables AzerothCore inchangées `guild`, `guild_member` et `guild_rank`.
//!
//! Correspondance : `guild.guildid` = identifiant envoyé au client, `leaderguid` = chef,
//! `motd` = annonce (`/gnotice`), `createdate` = date de création. `guild_member.rank` suit
//! `guild_rank.rid` : 0 = chef (classe 7 du client), 1 à 6 = classes 6 à 1. Les colonnes
//! WoW (emblème, banque, notes) restent à leur valeur par défaut.

use anyhow::Result;
use sqlx::{MySqlPool, Row};

/// Rangs créés avec chaque guilde : rid 0 à 6.
pub const RANKS: u8 = 7;
/// Droits AzerothCore : `GR_RIGHT_ALL` pour le chef, écoute et parole du canal de guilde pour
/// les autres rangs.
const LEADER_RIGHTS: u32 = 0x00DD_FFBF;
const MEMBER_RIGHTS: u32 = 0x0000_0003;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoredMember {
    pub guid: u32,
    pub name: String,
    pub level: u8,
    pub rank: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoredGuild {
    pub id: u32,
    pub name: String,
    pub leader: u32,
    pub notice: String,
    pub created: u32,
    pub members: Vec<StoredMember>,
}

/// Guildes enregistrées avec leurs membres encore existants (personnages supprimés exclus).
pub async fn load_all(db: &MySqlPool) -> Result<Vec<StoredGuild>> {
    let mut guilds: Vec<StoredGuild> =
        sqlx::query("SELECT guildid, name, leaderguid, motd, createdate FROM guild ORDER BY guildid")
            .fetch_all(db)
            .await?
            .into_iter()
            .map(|r| StoredGuild {
                id: r.get("guildid"),
                name: r.get("name"),
                leader: r.get("leaderguid"),
                notice: r.get("motd"),
                created: r.get("createdate"),
                members: Vec::new(),
            })
            .collect();
    let rows = sqlx::query(
        "SELECT gm.guildid, gm.guid, gm.`rank`, c.name, c.level FROM guild_member gm \
         JOIN characters c ON c.guid = gm.guid WHERE c.account <> 0 ORDER BY gm.guildid, gm.`rank`, gm.guid",
    )
    .fetch_all(db)
    .await?;
    for r in rows {
        let id: u32 = r.get("guildid");
        if let Some(g) = guilds.iter_mut().find(|g| g.id == id) {
            g.members.push(StoredMember {
                guid: r.get("guid"),
                name: crate::characters::text(&r, "name"),
                level: r.get("level"),
                rank: r.get("rank"),
            });
        }
    }
    Ok(guilds)
}

/// Plus grand identifiant de guilde utilisé.
pub async fn max_id(db: &MySqlPool) -> Result<u32> {
    let g: Option<u32> = sqlx::query_scalar("SELECT MAX(guildid) FROM guild").fetch_one(db).await?;
    Ok(g.unwrap_or(0))
}

/// Nom du rang `rid` : chef, puis classes 6 à 1 du client.
fn rank_name(rid: u8) -> String {
    if rid == 0 { "Chef de guilde".into() } else { format!("Classe {}", RANKS - rid) }
}

/// Nouvelle guilde : la ligne `guild`, ses 7 rangs et le chef pour seul membre.
pub async fn create(db: &MySqlPool, id: u32, name: &str, leader: u32, created: u32) -> Result<()> {
    let mut tx = db.begin().await?;
    sqlx::query("DELETE FROM guild_member WHERE guid = ?").bind(leader).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO guild (guildid, name, leaderguid, EmblemStyle, EmblemColor, BorderStyle, BorderColor, \
         BackgroundColor, info, motd, createdate, BankMoney) VALUES (?, ?, ?, 0, 0, 0, 0, 0, '', '', ?, 0)",
    )
    .bind(id)
    .bind(name)
    .bind(leader)
    .bind(created)
    .execute(&mut *tx)
    .await?;
    for rid in 0..RANKS {
        sqlx::query("INSERT INTO guild_rank (guildid, rid, rname, rights, BankMoneyPerDay) VALUES (?, ?, ?, ?, 0)")
            .bind(id)
            .bind(rid)
            .bind(rank_name(rid))
            .bind(if rid == 0 { LEADER_RIGHTS } else { MEMBER_RIGHTS })
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("INSERT INTO guild_member (guildid, guid, `rank`, pnote, offnote) VALUES (?, ?, 0, '', '')")
        .bind(id)
        .bind(leader)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn add_member(db: &MySqlPool, id: u32, member: u32, rank: u8) -> Result<()> {
    sqlx::query(
        "INSERT INTO guild_member (guildid, guid, `rank`, pnote, offnote) VALUES (?, ?, ?, '', '') \
         ON DUPLICATE KEY UPDATE guildid = VALUES(guildid), `rank` = VALUES(`rank`)",
    )
    .bind(id)
    .bind(member)
    .bind(rank)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn remove_member(db: &MySqlPool, member: u32) -> Result<()> {
    sqlx::query("DELETE FROM guild_member WHERE guid = ?").bind(member).execute(db).await?;
    Ok(())
}

pub async fn set_rank(db: &MySqlPool, member: u32, rank: u8) -> Result<()> {
    sqlx::query("UPDATE guild_member SET `rank` = ? WHERE guid = ?").bind(rank).bind(member).execute(db).await?;
    Ok(())
}

pub async fn set_leader(db: &MySqlPool, id: u32, leader: u32) -> Result<()> {
    sqlx::query("UPDATE guild SET leaderguid = ? WHERE guildid = ?").bind(leader).bind(id).execute(db).await?;
    Ok(())
}

pub async fn set_notice(db: &MySqlPool, id: u32, text: &str) -> Result<()> {
    sqlx::query("UPDATE guild SET motd = ? WHERE guildid = ?").bind(text).bind(id).execute(db).await?;
    Ok(())
}

/// Dissolution : la guilde, ses rangs, son journal et tous ses membres.
pub async fn delete(db: &MySqlPool, id: u32) -> Result<()> {
    let mut tx = db.begin().await?;
    for table in ["guild_member", "guild_rank", "guild_eventlog", "guild"] {
        sqlx::query(&format!("DELETE FROM {table} WHERE guildid = ?")).bind(id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}
