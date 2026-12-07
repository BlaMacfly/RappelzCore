//! Créatures d'invocation : `Creature.dbc` (db_creature.rdb, docs/re/summon_protocol.md §7).

use std::collections::HashMap;
use std::path::Path;

use crate::dbcstore::{NamedDbc, StoreError};

/// Groupe d'objets des cartes de créature (`Item.group`, +0xc de l'ItemResource) [O].
pub const CARD_ITEM_GROUP: i32 = 13;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CreatureDef {
    pub id: u32,
    pub name_id: i32,
    /// Grade de la carte, 0..5.
    pub rank: u8,
    /// Stade d'évolution 1..3 (0 : entrée technique).
    pub form: u8,
    /// Id de la forme suivante, 0 = aucune.
    pub evolve_target: u32,
    /// Objet « carte vierge » associé ; quatre cartes génériques couvrent la plupart des créatures.
    pub card_id: u32,
    pub walk_speed: i32,
    pub run_speed: i32,
    pub attack_range: i32,
    /// `is_riding_only` (+0x041) : 0 pas de monture, 1 monture seule (Ornitho, Lydian…), 2 monture qui
    /// combat aussi (dragons, licornes) [O valeurs, D sens].
    pub riding_only: i8,
    /// Vitesses de monture (+0x039 / +0x03d) : le client ne les lit pas, le serveur s'en sert [D].
    pub riding_walk_speed: i32,
    pub riding_run_speed: i32,
    /// Arbres de compétences de la forme (db_creature +0x392..+0x3a2, 5 × i32, 0 = aucun) : le client les
    /// lit pour la fenêtre d'apprentissage (FUN_0076a100) ; en pratique l'arbre vaut l'id de la forme [O].
    pub skill_trees: [i32; 5],
}

impl CreatureDef {
    /// Le client refuse de monter une créature dont `is_riding_only` < 1 (FUN_006c6b20, texte 0x177) [O].
    pub fn rideable(&self) -> bool {
        self.riding_only >= 1
    }

    /// Vitesse du cavalier : la plus grande des deux colonnes, dont l'ordre varie selon les fiches
    /// (Ornitho 80 / 200, dragon 280 / 100) [D].
    pub fn riding_speed(&self) -> i32 {
        self.riding_walk_speed.max(self.riding_run_speed)
    }

    /// Niveau maximal par stade, d'après la ferme à créatures du client (60 / 115 / 150) [O].
    pub fn max_level(&self) -> u16 {
        match self.form {
            0 | 1 => 60,
            2 => 115,
            _ => 150,
        }
    }

    /// Niveau à partir duquel la créature peut passer à `evolve_target` : 50 au stade 1, 100 au stade 2
    /// (textes 90100112 / 90400112 des éleveurs) [O, texte].
    pub fn evolve_level(&self) -> Option<u16> {
        match (self.form, self.evolve_target) {
            (_, 0) => None,
            (1, _) => Some(50),
            (2, _) => Some(100),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct CreatureBook {
    pub creatures: HashMap<u32, CreatureDef>,
}

impl CreatureBook {
    pub fn open(dbc_dir: &Path) -> Result<Self, StoreError> {
        Ok(Self::from_table(&NamedDbc::open(dbc_dir, "creature")?))
    }

    pub fn from_table(table: &NamedDbc) -> Self {
        let mut creatures = HashMap::new();
        for r in table.rows() {
            let Ok(id) = u32::try_from(r.id()) else { continue };
            creatures.entry(id).or_insert_with(|| CreatureDef {
                id,
                name_id: r.int("name_id"),
                rank: r.int("rank").clamp(0, 255) as u8,
                form: r.int("form").clamp(0, 255) as u8,
                evolve_target: r.int("evolve_target").max(0) as u32,
                card_id: r.int("card_id").max(0) as u32,
                walk_speed: r.int("walk_speed"),
                run_speed: r.int("run_speed"),
                attack_range: r.int("attack_range"),
                riding_only: r.int("is_riding_only").clamp(-128, 127) as i8,
                riding_walk_speed: r.int("riding_walk_speed"),
                riding_run_speed: r.int("riding_run_speed"),
                skill_trees: ["u_392", "u_396", "u_39a", "u_39e", "u_3a2"].map(|k| r.int(k)),
            });
        }
        Self { creatures }
    }

    pub fn get(&self, id: u32) -> Option<&CreatureDef> {
        self.creatures.get(&id)
    }

    /// Formes de la chaîne d'évolution jusqu'à `id` compris, de la première à `id` (le client remonte
    /// la forme précédente pour ses onglets, FUN_00660920). Chaque forme n'a qu'un antécédent dans les
    /// données ; la chaîne est bornée à 3 stades.
    pub fn chain(&self, id: u32) -> Vec<&CreatureDef> {
        let mut forms = Vec::new();
        let mut current = self.get(id);
        while let Some(c) = current.filter(|_| forms.len() < 3) {
            forms.push(c);
            current = self.creatures.values().find(|p| p.evolve_target == c.id && p.id != c.id);
        }
        forms.reverse();
        forms
    }

    /// Créature par défaut d'un objet carte : `Item.summon_id`, si l'objet est une carte connue.
    pub fn card_creature(&self, item_group: i32, summon_id: i32) -> u32 {
        u32::try_from(summon_id)
            .ok()
            .filter(|id| item_group == CARD_ITEM_GROUP && *id > 0 && self.creatures.contains_key(id))
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_cards_give_a_creature() {
        let mut b = CreatureBook::default();
        b.creatures.insert(1801, CreatureDef { id: 1801, form: 1, ..Default::default() });
        assert_eq!(b.card_creature(13, 1801), 1801);
        assert_eq!(b.card_creature(13, 0), 0, "carte vierge");
        assert_eq!(b.card_creature(130, 1801), 0, "autre groupe");
        assert_eq!(b.card_creature(13, 42), 0, "créature inconnue");
        assert_eq!(b.card_creature(13, -5), 0);
        assert_eq!([0u8, 1, 2, 3].map(|form| CreatureDef { form, ..Default::default() }.max_level()), [60, 60, 115, 150]);
        let at = |form, evolve_target| CreatureDef { form, evolve_target, ..Default::default() }.evolve_level();
        assert_eq!([at(1, 2), at(2, 3), at(3, 0), at(1, 0), at(0, 5)], [Some(50), Some(100), None, None, None]);
        let mount = |riding_only, riding_walk_speed, riding_run_speed| CreatureDef { riding_only, riding_walk_speed, riding_run_speed, ..Default::default() };
        assert_eq!([mount(0, 50, 100), mount(1, 80, 200), mount(2, 280, 100), mount(-1, 0, 0)].map(|c| (c.rideable(), c.riding_speed())),
            [(false, 100), (true, 200), (true, 280), (false, 0)]);
    }

    /// Vraies tables converties, si présentes (non publiées).
    #[test]
    fn real_table_when_available() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client-data/server-data/dbc");
        let Ok(book) = CreatureBook::open(&dir) else { return };
        assert_eq!(book.creatures.len(), 3543);
        let c = book.get(1401).expect("créature 1401");
        assert_eq!((c.form, c.evolve_target, c.card_id), (1, 1402, 540001));
        // Toute évolution mène à une créature existante.
        assert!(book.creatures.values().filter(|c| c.evolve_target > 0).all(|c| book.get(c.evolve_target).is_some()));
        // Une forme suivante est toujours d'un stade de plus : seuils 50 puis 100.
        assert!(book.creatures.values().filter(|c| c.evolve_target > 0).all(|c| book.get(c.evolve_target).unwrap().form == c.form + 1));
        let wolf = book.get(2901).unwrap();
        assert_eq!((wolf.form, wolf.evolve_target, wolf.evolve_level()), (1, 2902, Some(50)));
        // Montures : 23 « monture seule », 13 qui combattent aussi ; le loup n'en est pas une.
        assert_eq!(book.creatures.values().filter(|c| c.riding_only == 1).count(), 23);
        assert_eq!(book.creatures.values().filter(|c| c.riding_only == 2).count(), 13);
        assert!(!wolf.rideable());
        let ornitho = book.get(1001).unwrap();
        assert_eq!((ornitho.rideable(), ornitho.riding_speed()), (true, 200));
        assert_eq!(book.get(2703).map(|c| (c.riding_only, c.riding_speed())), Some((2, 280)));
        // Arbres de compétences : celui de la forme, et la chaîne d'évolution remonte jusqu'au stade 1.
        assert_eq!(book.get(1801).unwrap().skill_trees, [1801, 0, 0, 0, 0]);
        let ids: Vec<u32> = book.chain(2903).iter().map(|c| c.id).collect();
        assert_eq!(ids, vec![2901, 2902, 2903]);
        assert_eq!(book.chain(2901).len(), 1);
        assert!(book.chain(0).is_empty());
    }
}
