//! Réglages enregistrés par le client, dans la table AzerothCore inchangée `character_account_data`.
//!
//! AzerothCore y range ce que le client WoW téléverse (CMSG_UPDATE_ACCOUNT_DATA) pour le lui rendre à
//! la connexion. Le client Rappelz fait de même avec TS_CS_SET_PROPERTY (508) : quatre chaînes que le
//! serveur ne lit pas (`docs/re/settings_protocol.md`). `data` (blob) garde leurs octets tels quels,
//! `time` la date d'écriture.
//!
//! Les types repris sont ceux qu'AzerothCore réserve au personnage (`PER_CHARACTER_*_CACHE`). Le
//! tableau de correspondance avec les noms Rappelz est dans le serveur de monde (`client_settings.rs`).

use anyhow::Result;
use sqlx::{MySqlPool, Row};

/// `PER_CHARACTER_CONFIG_CACHE`.
pub const CONFIG: u8 = 1;
/// `PER_CHARACTER_BINDINGS_CACHE`.
pub const BINDINGS: u8 = 3;
/// `PER_CHARACTER_MACROS_CACHE`.
pub const MACROS: u8 = 5;
/// `PER_CHARACTER_LAYOUT_CACHE`.
pub const LAYOUT: u8 = 6;

/// Toutes les lignes du personnage : (type, données).
pub async fn load(db: &MySqlPool, guid: u32) -> Result<Vec<(u8, Vec<u8>)>> {
    let rows = sqlx::query("SELECT type, data FROM character_account_data WHERE guid = ? ORDER BY type")
        .bind(guid)
        .fetch_all(db)
        .await?;
    rows.iter().map(|r| Ok((r.try_get::<u8, _>("type")?, r.try_get::<Vec<u8>, _>("data")?))).collect()
}

/// Remplace une ligne (requête `CHAR_REP_PLAYER_ACCOUNT_DATA` d'AzerothCore).
pub async fn save(db: &MySqlPool, guid: u32, kind: u8, data: &[u8]) -> Result<()> {
    sqlx::query("REPLACE INTO character_account_data (guid, type, time, data) VALUES (?, ?, UNIX_TIMESTAMP(), ?)")
        .bind(guid)
        .bind(kind)
        .bind(data)
        .execute(db)
        .await?;
    Ok(())
}
