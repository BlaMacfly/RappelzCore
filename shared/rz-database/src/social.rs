//! Amis et liste noire dans la table AzerothCore inchangée `character_social`.
//!
//! Comme AzerothCore (`PlayerSocial`), une ligne par couple (`guid`, `friend`) porte un
//! masque `flags` : 1 = ami (`SOCIAL_FLAG_FRIEND`), 2 = ignoré (`SOCIAL_FLAG_IGNORED`). La
//! ligne disparaît quand le masque retombe à 0. `note` reste vide (le client n'en a pas).

use anyhow::Result;
use sqlx::{MySqlPool, Row};

pub const FLAG_FRIEND: u8 = 1;
pub const FLAG_IGNORED: u8 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredContact {
    /// Propriétaire de la liste.
    pub owner: u32,
    pub guid: u32,
    pub name: String,
    pub flags: u8,
}

/// Toutes les relations entre personnages existants (supprimés exclus des deux côtés).
pub async fn load_all(db: &MySqlPool) -> Result<Vec<StoredContact>> {
    let rows = sqlx::query(
        "SELECT s.guid, s.friend, s.flags, c.name FROM character_social s \
         JOIN characters c ON c.guid = s.friend JOIN characters o ON o.guid = s.guid \
         WHERE c.account <> 0 AND o.account <> 0 ORDER BY s.guid, c.name",
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| StoredContact {
            owner: r.get("guid"),
            guid: r.get("friend"),
            name: crate::characters::text(&r, "name"),
            flags: r.get("flags"),
        })
        .collect())
}

/// Personnage existant par nom exact (`characters.name` est en collation binaire) : (guid, nom).
pub async fn find_character(db: &MySqlPool, name: &str) -> Result<Option<(u32, String)>> {
    let row = sqlx::query("SELECT guid, name FROM characters WHERE name = ? AND account <> 0 AND deleteDate IS NULL")
        .bind(name)
        .fetch_optional(db)
        .await?;
    Ok(row.map(|r| (r.get("guid"), crate::characters::text(&r, "name"))))
}

/// Ajoute `flag` à la relation (`owner`, `other`), en créant la ligne au besoin.
pub async fn add_flag(db: &MySqlPool, owner: u32, other: u32, flag: u8) -> Result<()> {
    let mut tx = db.begin().await?;
    let current: Option<u8> = sqlx::query_scalar("SELECT flags FROM character_social WHERE guid = ? AND friend = ? FOR UPDATE")
        .bind(owner)
        .bind(other)
        .fetch_optional(&mut *tx)
        .await?;
    match current {
        Some(flags) => {
            sqlx::query("UPDATE character_social SET flags = ? WHERE guid = ? AND friend = ?")
                .bind(flags | flag)
                .bind(owner)
                .bind(other)
                .execute(&mut *tx)
                .await?;
        }
        None => {
            sqlx::query("INSERT INTO character_social (guid, friend, flags, note) VALUES (?, ?, ?, '')")
                .bind(owner)
                .bind(other)
                .bind(flag)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

/// Retire `flag` de la relation ; la ligne est supprimée quand il ne reste aucun drapeau.
pub async fn remove_flag(db: &MySqlPool, owner: u32, other: u32, flag: u8) -> Result<()> {
    let mut tx = db.begin().await?;
    sqlx::query("UPDATE character_social SET flags = flags & ? WHERE guid = ? AND friend = ?")
        .bind(!flag)
        .bind(owner)
        .bind(other)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM character_social WHERE guid = ? AND friend = ? AND flags = 0")
        .bind(owner)
        .bind(other)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Personnage supprimé : ses listes et sa présence dans celles des autres, comme
/// `Player::DeleteFromDB` d'AzerothCore.
pub async fn forget(db: &MySqlPool, guid: u32) -> Result<()> {
    sqlx::query("DELETE FROM character_social WHERE guid = ? OR friend = ?").bind(guid).bind(guid).execute(db).await?;
    Ok(())
}
