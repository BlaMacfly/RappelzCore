//! Créatures d'invocation dans la table AzerothCore inchangée `character_pet`.
//!
//! Correspondance : `id` = guid de l'objet carte (`item_instance.guid`), `entry` = id de
//! db_creature, `owner` = personnage, `slot` = place dans la formation (0..5) ou
//! [`NOT_IN_FORMATION`] (100, valeur `PET_SAVE_NOT_IN_SLOT` d'AzerothCore).
//!
//! La créature suit sa carte : après un échange, le nouveau propriétaire de l'objet retrouve
//! la ligne par son guid. `characters::delete_item` supprime la ligne avec l'objet.
//!
//! Progression propre aux créatures ([`PetProgress`]) :
//! - `character_pet.abdata` (texte libre d'AzerothCore) : paires `clé=valeur` séparées par `;`, soit
//!   `jp` (JP de la créature) et `ev_1_level` / `ev_2_level` (niveau atteint aux stades 1 et 2, noms
//!   des valeurs de créature du serveur d'origine, cf. `set_creature_value` dans le client) ;
//! - `pet_spell` : une ligne par compétence apprise, `guid` = carte, `spell` = id db_skill,
//!   `active` = niveau de la compétence (≤ 10 pour une créature).

use anyhow::Result;
use sqlx::{MySqlPool, Row};
use std::collections::BTreeMap;

/// JP, niveaux de stade et compétences d'une créature.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PetProgress {
    /// Contenu de `abdata` ; les clés inconnues sont conservées.
    pub data: BTreeMap<String, String>,
    pub skills: BTreeMap<u32, u8>,
}

impl PetProgress {
    pub fn decode(abdata: &str) -> BTreeMap<String, String> {
        abdata
            .split(';')
            .filter_map(|pair| pair.split_once('='))
            .filter(|(k, _)| !k.is_empty())
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    pub fn encode(&self) -> String {
        self.data.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(";")
    }

    pub fn jp(&self) -> i64 {
        self.data.get("jp").and_then(|v| v.parse().ok()).filter(|v| *v >= 0).unwrap_or(0)
    }

    pub fn set_jp(&mut self, jp: i64) {
        self.data.insert("jp".into(), jp.max(0).to_string());
    }

    /// Niveau atteint au stade `stage` (1 ou 2) avant l'évolution, s'il a été enregistré.
    pub fn stage_level(&self, stage: u8) -> Option<u16> {
        self.data.get(&format!("ev_{stage}_level")).and_then(|v| v.parse().ok()).filter(|v| *v > 0)
    }

    pub fn set_stage_level(&mut self, stage: u8, level: u16) {
        self.data.insert(format!("ev_{stage}_level"), level.to_string());
    }
}

/// Progression d'une créature (`abdata` et `pet_spell`) ; vide si la ligne n'existe pas.
pub async fn progress(db: &MySqlPool, card: u32) -> Result<PetProgress> {
    let data = sqlx::query("SELECT abdata FROM character_pet WHERE id = ?")
        .bind(card)
        .fetch_optional(db)
        .await?
        .and_then(|r| r.get::<Option<String>, _>("abdata"))
        .map(|a| PetProgress::decode(&a))
        .unwrap_or_default();
    let skills = sqlx::query("SELECT spell, active FROM pet_spell WHERE guid = ?")
        .bind(card)
        .fetch_all(db)
        .await?
        .into_iter()
        .filter_map(|r| {
            let (spell, level): (u32, u8) = (r.get("spell"), r.get("active"));
            (spell > 0 && level > 0).then_some((spell, level))
        })
        .collect();
    Ok(PetProgress { data, skills })
}

/// Apprentissage : JP restants et niveau de la compétence, dans une transaction.
pub async fn learn_skill(db: &MySqlPool, card: u32, progress: &PetProgress, skill: u32, level: u8) -> Result<()> {
    let mut tx = db.begin().await?;
    sqlx::query("UPDATE character_pet SET abdata = ?, savetime = UNIX_TIMESTAMP() WHERE id = ?")
        .bind(progress.encode())
        .bind(card)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO pet_spell (guid, spell, active) VALUES (?, ?, ?) ON DUPLICATE KEY UPDATE active = VALUES(active)")
        .bind(card)
        .bind(skill)
        .bind(level)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

pub const NOT_IN_FORMATION: u8 = 100;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pet {
    /// Guid de l'objet carte.
    pub card: u32,
    pub entry: u32,
    pub level: u16,
    pub exp: u32,
    pub name: String,
    pub slot: u8,
}

/// Créature liée à une carte, avec son propriétaire enregistré.
pub async fn by_card(db: &MySqlPool, card: u32) -> Result<Option<(u32, Pet)>> {
    let row = sqlx::query("SELECT owner, entry, level, exp, name, slot FROM character_pet WHERE id = ?")
        .bind(card)
        .fetch_optional(db)
        .await?;
    Ok(row.map(|r| {
        let pet = Pet {
            card,
            entry: r.get("entry"),
            level: r.get("level"),
            exp: r.get("exp"),
            name: r.get("name"),
            slot: r.get("slot"),
        };
        (r.get("owner"), pet)
    }))
}

pub async fn insert(db: &MySqlPool, owner: u32, pet: &Pet) -> Result<()> {
    sqlx::query(
        "INSERT INTO character_pet (id, entry, owner, level, exp, name, slot, curhealth, curmana, savetime, abdata) \
         VALUES (?, ?, ?, ?, ?, ?, ?, 1, 0, UNIX_TIMESTAMP(), '')",
    )
    .bind(pet.card)
    .bind(pet.entry)
    .bind(owner)
    .bind(pet.level)
    .bind(pet.exp)
    .bind(&pet.name)
    .bind(pet.slot)
    .execute(db)
    .await?;
    Ok(())
}

/// Niveau, EXP cumulée et `abdata` (JP) d'une créature.
pub async fn save_progress(db: &MySqlPool, card: u32, level: u16, exp: u32, progress: &PetProgress) -> Result<()> {
    sqlx::query("UPDATE character_pet SET level = ?, exp = ?, abdata = ?, savetime = UNIX_TIMESTAMP() WHERE id = ?")
        .bind(level)
        .bind(exp)
        .bind(progress.encode())
        .bind(card)
        .execute(db)
        .await?;
    Ok(())
}

/// La carte a changé de main : nouveau propriétaire, hors formation.
pub async fn transfer(db: &MySqlPool, card: u32, owner: u32) -> Result<()> {
    sqlx::query("UPDATE character_pet SET owner = ?, slot = ? WHERE id = ?")
        .bind(owner)
        .bind(NOT_IN_FORMATION)
        .bind(card)
        .execute(db)
        .await?;
    Ok(())
}

/// Évolution : nouvelle forme (`entry`) et nom, le niveau et l'EXP sont gardés ; `abdata` garde le
/// niveau atteint au stade quitté.
pub async fn evolve(db: &MySqlPool, card: u32, entry: u32, name: &str, progress: &PetProgress) -> Result<()> {
    sqlx::query("UPDATE character_pet SET entry = ?, name = ?, abdata = ?, savetime = UNIX_TIMESTAMP() WHERE id = ?")
        .bind(entry)
        .bind(name)
        .bind(progress.encode())
        .bind(card)
        .execute(db)
        .await?;
    Ok(())
}

/// Nouveau nom (objet « Change-Nom de Créature ») ; `renamed` comme le renommage de familier d'AzerothCore.
pub async fn rename(db: &MySqlPool, card: u32, name: &str) -> Result<()> {
    sqlx::query("UPDATE character_pet SET name = ?, renamed = 1 WHERE id = ?").bind(name).bind(card).execute(db).await?;
    Ok(())
}

/// Enregistre la formation complète (carte, emplacement) en une transaction.
pub async fn save_formation(db: &MySqlPool, owner: u32, slots: &[(u32, u8)]) -> Result<()> {
    let mut tx = db.begin().await?;
    for (card, slot) in slots {
        sqlx::query("UPDATE character_pet SET slot = ? WHERE id = ? AND owner = ?")
            .bind(slot)
            .bind(card)
            .bind(owner)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod progress_tests {
    use super::*;

    #[test]
    fn abdata_pairs_round_trip_and_bad_values_fall_back() {
        let mut p = PetProgress { data: PetProgress::decode("jp=12;ev_1_level=50;autre=x;junk"), ..Default::default() };
        assert_eq!((p.jp(), p.stage_level(1), p.stage_level(2)), (12, Some(50), None));
        p.set_jp(-5);
        p.set_stage_level(2, 104);
        assert_eq!(p.encode(), "autre=x;ev_1_level=50;ev_2_level=104;jp=0");
        assert_eq!(PetProgress { data: PetProgress::decode("jp=abc"), ..Default::default() }.jp(), 0);
        assert!(PetProgress::decode("").is_empty());
    }
}
