//! Typed skill learning from converted Skill/SkillTree/Job data.
//! This covers learning only; casting costs/effects and inherited job trees are separate.
use crate::dbcstore::{NamedDbc, StoreError};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

pub const MAX_SKILL_LEVEL: u8 = 50;
pub const MAX_SKILLS: usize = 512;

#[derive(Clone, Debug)]
pub struct SkillDefinition {
    pub id: u32,
    pub valid: bool,
    pub passive: bool,
    pub learning_jp: [i64; 50],
}
#[derive(Clone, Debug, PartialEq)]
pub struct LearningRule {
    pub tree: i32,
    pub skill: u32,
    pub group: i32,
    pub min: u8,
    pub max: u8,
    pub player_level: u16,
    pub job_level: u16,
    pub ratio: f32,
    pub prerequisites: [(u32, u8); 3],
    pub enhance_min: i32,
    pub enhance_max: i32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LearnStatus {
    Ready,
    NotEnoughJp,
    Prerequisite,
    JobLevel,
    PlayerLevel,
    Maximum,
    UnsupportedRule,
    InvalidData,
    WrongJob,
    UnknownSkill,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LearningOffer {
    pub skill: u32,
    pub learned: u8,
    pub next: u8,
    pub maximum: u8,
    pub cost: Option<i64>,
    pub player_level: u16,
    pub job_level: u16,
    pub prerequisites: [(u32, u8); 3],
    pub passive: bool,
    pub status: LearnStatus,
}
/// Un stade d'une créature pour l'apprentissage : arbre de la forme et niveau atteint dans ce stade.
/// Le client filtre les lignes par `job_lv` ≤ niveau du stade (FUN_0076a100) [O].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreatureStage {
    pub tree: i32,
    pub level: u16,
}

#[derive(Default)]
pub struct SkillBook {
    definitions: HashMap<u32, SkillDefinition>,
    rules: HashMap<i32, BTreeMap<u32, Vec<LearningRule>>>,
    jobs: HashMap<i32, i32>,
}

impl SkillBook {
    pub fn open(directory: &Path) -> Result<Self, StoreError> {
        let definitions = NamedDbc::open(directory, "skill")?;
        let rules = NamedDbc::open(directory, "skilltree")?;
        let jobs = NamedDbc::open(directory, "job")?;
        let definitions = definitions
            .rows()
            .filter(|r| r.id() > 0)
            .map(|r| SkillDefinition {
                id: r.id() as u32,
                valid: r.int("is_valid") == 1,
                // Legacy column name: this byte is is_active (0 = passive).
                passive: r.int("is_passive") == 0,
                learning_jp: std::array::from_fn(|i| i64::from(r.int(&format!("jp_{:02}", i + 1)))),
            })
            .collect();
        // Never use by_id here: many rows share the same tree and skill (level tiers).
        let rules = rules
            .rows()
            .filter_map(|r| {
                let min = u8::try_from(r.int("min_skill_lv")).ok()?;
                let max = u8::try_from(r.int("max_skill_lv")).ok()?;
                let player_level = u16::try_from(r.int("lv")).ok()?;
                let job_level = u16::try_from(r.int("job_lv")).ok()?;
                let skill = u32::try_from(r.int("skill_id")).ok()?;
                let mut prerequisites = [(0, 0); 3];
                for (i, p) in prerequisites.iter_mut().enumerate() {
                    *p = (
                        u32::try_from(r.int(&format!("need_skill_id_{}", i + 1))).ok()?,
                        u8::try_from(r.int(&format!("need_skill_lv_{}", i + 1))).ok()?,
                    );
                }
                Some(LearningRule {
                    tree: r.int("skill_tree_id"),
                    skill,
                    group: r.int("skill_group_id"),
                    min,
                    max,
                    player_level,
                    job_level,
                    ratio: r.float("jp_ratio"),
                    prerequisites,
                    enhance_min: r.int("cenhance_min"),
                    enhance_max: r.int("cenhance_max"),
                })
            })
            .collect();
        let jobs = jobs
            .rows()
            .map(|r| (r.id(), r.int("skill_tree_id")))
            .collect();
        Ok(Self::from_parts(definitions, rules, jobs))
    }
    pub fn from_parts(
        definitions: Vec<SkillDefinition>,
        rules: Vec<LearningRule>,
        jobs: Vec<(i32, i32)>,
    ) -> Self {
        let mut book = Self {
            definitions: definitions.into_iter().map(|s| (s.id, s)).collect(),
            jobs: jobs.into_iter().collect(),
            ..Default::default()
        };
        for rule in rules {
            let entries = book
                .rules
                .entry(rule.tree)
                .or_default()
                .entry(rule.skill)
                .or_default();
            if !entries.contains(&rule) {
                entries.push(rule);
            }
        }
        book
    }
    pub fn counts(&self) -> (usize, usize, usize) {
        (
            self.definitions.len(),
            self.rules
                .values()
                .flat_map(|t| t.values())
                .map(Vec::len)
                .sum(),
            self.jobs.len(),
        )
    }
    pub fn has_job(&self, job: i32) -> bool {
        self.jobs
            .get(&job)
            .is_some_and(|tree| self.rules.contains_key(tree))
    }
    pub fn offer(
        &self,
        job: i32,
        player_level: u8,
        job_level: i32,
        jp: i64,
        learned: &BTreeMap<u32, u8>,
        skill: u32,
    ) -> LearningOffer {
        let rules = self
            .jobs
            .get(&job)
            .and_then(|tree| self.rules.get(tree))
            .and_then(|tree| tree.get(&skill))
            .map(|r| r.iter().collect::<Vec<_>>())
            .unwrap_or_default();
        self.quote(
            skill,
            jp,
            learned,
            rules,
            |rule| rule.group == 0 && rule.enhance_min <= 0 && rule.enhance_max >= 0,
            |rule| {
                if u16::from(player_level) < rule.player_level {
                    Some(LearnStatus::PlayerLevel)
                } else if job_level < i32::from(rule.job_level) {
                    Some(LearnStatus::JobLevel)
                } else {
                    None
                }
            },
        )
    }

    /// Offre d'apprentissage pour une créature (TS_CS_LEARN_SKILL avec son handle). Règles du client
    /// (FUN_0076a100 / FUN_0076a900) : lignes des arbres de toutes ses formes, `job_lv` ≤ niveau du stade
    /// de la ligne, `cenhance_min` ≤ amélioration de la carte ≤ `cenhance_max`, prérequis, coût =
    /// `jp_L` de db_skill × `jp_ratio` ; la colonne `lv` n'est pas lue. Statut `JobLevel` = niveau de
    /// la créature insuffisant ; `Prerequisite` couvre aussi une carte pas assez améliorée.
    pub fn creature_offer(
        &self,
        stages: &[CreatureStage],
        enhance: i32,
        jp: i64,
        learned: &BTreeMap<u32, u8>,
        skill: u32,
    ) -> LearningOffer {
        let rules = stages
            .iter()
            .filter_map(|stage| self.rules.get(&stage.tree).and_then(|tree| tree.get(&skill)))
            .flatten()
            .collect::<Vec<_>>();
        let level_of = |tree: i32| stages.iter().find(|s| s.tree == tree).map_or(0, |s| s.level);
        self.quote(
            skill,
            jp,
            learned,
            rules,
            // Les lignes à compétence aléatoire (groupe) ne sont pas prises en charge.
            |rule| rule.group == 0,
            |rule| {
                if level_of(rule.tree) < rule.job_level {
                    Some(LearnStatus::JobLevel)
                } else if enhance < rule.enhance_min || enhance > rule.enhance_max {
                    Some(LearnStatus::Prerequisite)
                } else {
                    None
                }
            },
        )
    }

    /// Compétences des arbres d'une créature et compétences déjà apprises, avec leur offre.
    pub fn creature_catalog(
        &self,
        stages: &[CreatureStage],
        enhance: i32,
        jp: i64,
        learned: &BTreeMap<u32, u8>,
    ) -> Vec<LearningOffer> {
        let mut ids: BTreeSet<u32> = stages
            .iter()
            .filter_map(|stage| self.rules.get(&stage.tree))
            .flat_map(|t| t.keys().copied())
            .collect();
        ids.extend(learned.keys().copied());
        ids.into_iter()
            .take(MAX_SKILLS + 1)
            .map(|id| self.creature_offer(stages, enhance, jp, learned, id))
            .collect()
    }

    /// Calcul commun : niveau suivant, palier de la ligne, coût, contrôles. `supported` écarte les
    /// lignes non prises en charge ; `gate` renvoie le statut d'un niveau/stade insuffisant.
    fn quote(
        &self,
        skill: u32,
        jp: i64,
        learned: &BTreeMap<u32, u8>,
        rules: Vec<&LearningRule>,
        supported: impl Fn(&LearningRule) -> bool,
        gate: impl Fn(&LearningRule) -> Option<LearnStatus>,
    ) -> LearningOffer {
        let current = learned.get(&skill).copied().unwrap_or(0);
        let mut base = LearningOffer {
            skill,
            learned: current,
            next: current
                .checked_add(1)
                .filter(|n| *n <= MAX_SKILL_LEVEL)
                .unwrap_or(0),
            maximum: current,
            cost: None,
            player_level: 0,
            job_level: 0,
            prerequisites: [(0, 0); 3],
            passive: false,
            status: LearnStatus::UnknownSkill,
        };
        let Some(definition) = self.definitions.get(&skill) else {
            return base;
        };
        base.passive = definition.passive;
        if !definition.valid || jp < 0 || current > MAX_SKILL_LEVEL {
            base.status = LearnStatus::InvalidData;
            return base;
        }
        if rules.is_empty() {
            base.status = LearnStatus::WrongJob;
            return base;
        }
        base.maximum = rules
            .iter()
            .map(|r| r.max.min(MAX_SKILL_LEVEL))
            .max()
            .unwrap_or(current)
            .max(current);
        if base.next == 0 || base.next > base.maximum {
            base.status = LearnStatus::Maximum;
            return base;
        }
        let mut candidates = Vec::new();
        for rule in rules
            .iter()
            .filter(|r| r.min <= base.next && base.next <= r.max)
        {
            let mut offer = base.clone();
            offer.player_level = rule.player_level;
            offer.job_level = rule.job_level;
            offer.prerequisites = rule.prerequisites;
            if rule
                .prerequisites
                .iter()
                .any(|(id, level)| (*id == 0) != (*level == 0) || *level > MAX_SKILL_LEVEL)
            {
                offer.status = LearnStatus::InvalidData;
            } else if !supported(rule) {
                offer.status = LearnStatus::UnsupportedRule;
            } else {
                let raw = definition.learning_jp[(base.next - 1) as usize];
                let scaled = raw as f64 * f64::from(rule.ratio);
                if raw < 0
                    || !rule.ratio.is_finite()
                    || rule.ratio < 0.0
                    || !scaled.is_finite()
                    || scaled >= i64::MAX as f64
                {
                    offer.status = LearnStatus::InvalidData;
                } else {
                    offer.cost = Some(scaled.trunc() as i64);
                    offer.status = if let Some(status) = gate(rule) {
                        status
                    } else if rule.prerequisites.iter().any(|(id, level)| {
                        *id != 0 && learned.get(id).copied().unwrap_or(0) < *level
                    }) {
                        LearnStatus::Prerequisite
                    } else if jp < offer.cost.unwrap() {
                        LearnStatus::NotEnoughJp
                    } else {
                        LearnStatus::Ready
                    };
                }
            }
            candidates.push(offer);
        }
        candidates.sort_by_key(|o| {
            (
                o.status,
                o.player_level,
                o.job_level,
                o.cost,
                o.prerequisites,
            )
        });
        if let Some(offer) = candidates.first() {
            let mut result = offer.clone();
            // Conflicting eligible costs are ambiguous data; never pick a cheaper branch silently.
            if result.status == LearnStatus::Ready
                && candidates
                    .iter()
                    .any(|o| o.status == LearnStatus::Ready && o.cost != result.cost)
            {
                result.status = LearnStatus::InvalidData;
                result.cost = None;
            }
            result
        } else {
            base.status = LearnStatus::UnsupportedRule;
            base
        }
    }
    pub fn catalog(
        &self,
        job: i32,
        player_level: u8,
        job_level: i32,
        jp: i64,
        learned: &BTreeMap<u32, u8>,
    ) -> Vec<LearningOffer> {
        let mut ids: BTreeSet<u32> = self
            .jobs
            .get(&job)
            .and_then(|t| self.rules.get(t))
            .map(|t| t.keys().copied().collect())
            .unwrap_or_default();
        ids.extend(learned.keys().copied());
        ids.into_iter()
            .take(MAX_SKILLS + 1)
            .map(|id| self.offer(job, player_level, job_level, jp, learned, id))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rule(skill: u32) -> LearningRule {
        LearningRule {
            tree: 10,
            skill,
            group: 0,
            min: 1,
            max: 3,
            player_level: 1,
            job_level: 1,
            ratio: 1.0,
            prerequisites: [(0, 0); 3],
            enhance_min: 0,
            enhance_max: 5,
        }
    }
    fn book(rules: Vec<LearningRule>) -> SkillBook {
        SkillBook::from_parts(
            vec![
                SkillDefinition {
                    id: 42,
                    valid: true,
                    passive: false,
                    learning_jp: [10; 50],
                },
                SkillDefinition {
                    id: 43,
                    valid: true,
                    passive: true,
                    learning_jp: [3; 50],
                },
            ],
            rules,
            vec![(100, 10)],
        )
    }
    #[test]
    fn learning_cost_and_requirements_are_data_backed_with_zero_and_wide_jp() {
        let mut r = rule(42);
        r.ratio = 1.25;
        r.player_level = 2;
        r.job_level = 3;
        r.prerequisites[0] = (43, 1);
        let b = book(vec![r]);
        let mut known = BTreeMap::new();
        assert_eq!(
            b.offer(100, 1, 3, 100, &known, 42).status,
            LearnStatus::PlayerLevel
        );
        assert_eq!(
            b.offer(100, 2, 1, 100, &known, 42).status,
            LearnStatus::JobLevel
        );
        assert_eq!(
            b.offer(100, 2, 3, 100, &known, 42).status,
            LearnStatus::Prerequisite
        );
        known.insert(43, 1);
        let o = b.offer(100, 2, 3, 11, &known, 42);
        assert_eq!((o.status, o.cost), (LearnStatus::NotEnoughJp, Some(12)));
        assert_eq!(
            b.offer(100, 2, 3, i64::MAX, &known, 42).status,
            LearnStatus::Ready
        );
        let mut free = rule(43);
        free.ratio = 0.0;
        let b = book(vec![free]);
        assert_eq!(b.offer(100, 1, 1, 0, &BTreeMap::new(), 43).cost, Some(0));
    }
    #[test]
    fn all_tier_rows_are_retained_instead_of_last_row_wins() {
        let mut low = rule(42);
        low.max = 1;
        let mut high = rule(42);
        high.max = 3;
        high.player_level = 10;
        let b = book(vec![high.clone(), low.clone(), low.clone()]);
        assert_eq!(b.counts().1, 2);
        assert_eq!(
            b.offer(100, 1, 1, 100, &BTreeMap::new(), 42).status,
            LearnStatus::Ready
        );
        assert_eq!(
            b.offer(100, 1, 1, 100, &BTreeMap::from([(42, 1)]), 42)
                .status,
            LearnStatus::PlayerLevel
        );
        assert_eq!(
            b.offer(100, 10, 1, 100, &BTreeMap::from([(42, 1)]), 42)
                .status,
            LearnStatus::Ready
        );
        assert_eq!(
            b.offer(100, 10, 1, 100, &BTreeMap::from([(42, 3)]), 42)
                .status,
            LearnStatus::Maximum
        );
    }
    #[test]
    fn unsupported_and_ambiguous_rules_and_invalid_costs_fail_closed() {
        let mut bad = rule(42);
        bad.group = 1;
        assert_eq!(
            book(vec![bad])
                .offer(100, 1, 1, 100, &BTreeMap::new(), 42)
                .status,
            LearnStatus::UnsupportedRule
        );
        let mut alternate = rule(42);
        alternate.ratio = 2.0;
        assert_eq!(
            book(vec![rule(42), alternate])
                .offer(100, 1, 1, 100, &BTreeMap::new(), 42)
                .status,
            LearnStatus::InvalidData
        );
        for ratio in [f32::NAN, f32::INFINITY, -1.0, f32::MAX] {
            let mut r = rule(42);
            r.ratio = ratio;
            assert_eq!(
                book(vec![r])
                    .offer(100, 1, 1, 100, &BTreeMap::new(), 42)
                    .status,
                LearnStatus::InvalidData
            );
        }
        assert_eq!(
            book(vec![rule(42)])
                .offer(200, 1, 1, 100, &BTreeMap::new(), 42)
                .status,
            LearnStatus::WrongJob
        );
    }
    #[test]
    fn creature_rules_use_stage_level_card_enhancement_and_every_form_tree() {
        let mut first = rule(42);
        first.tree = 1801;
        first.job_level = 10;
        first.player_level = 99; // colonne `lv` : ignorée pour une créature
        let mut second = rule(43);
        second.tree = 1802;
        second.enhance_min = 2;
        let b = book(vec![first, second]);
        let stages = [CreatureStage { tree: 1801, level: 9 }, CreatureStage { tree: 1802, level: 60 }];
        let none = BTreeMap::new();
        assert_eq!(b.creature_offer(&stages, 0, 100, &none, 42).status, LearnStatus::JobLevel);
        let stages = [CreatureStage { tree: 1801, level: 10 }, CreatureStage { tree: 1802, level: 60 }];
        let o = b.creature_offer(&stages, 0, 100, &none, 42);
        assert_eq!((o.status, o.cost, o.next), (LearnStatus::Ready, Some(10), 1));
        assert_eq!(b.creature_offer(&stages, 1, 100, &none, 43).status, LearnStatus::Prerequisite);
        assert_eq!(b.creature_offer(&stages, 2, 100, &none, 43).status, LearnStatus::Ready);
        assert_eq!(b.creature_offer(&stages[..1], 2, 100, &none, 43).status, LearnStatus::WrongJob);
        assert_eq!(b.creature_offer(&stages, 0, 9, &none, 42).status, LearnStatus::NotEnoughJp);
        assert_eq!(b.creature_offer(&stages, 0, 100, &BTreeMap::from([(42, 3)]), 42).status, LearnStatus::Maximum);
        let ids: Vec<u32> = b.creature_catalog(&stages, 0, 0, &none).iter().map(|o| o.skill).collect();
        assert_eq!(ids, vec![42, 43]);
        // L'arbre d'un métier de joueur ne sert pas à une créature, et inversement.
        assert_eq!(b.offer(100, 99, 99, 100, &none, 42).status, LearnStatus::WrongJob);
    }
    #[test]
    fn available_local_creature_trees_follow_the_form_id() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client-data/server-data/dbc");
        if !path.join("Skill.dbc").exists() {
            return;
        }
        let b = SkillBook::open(&path).unwrap();
        let none = BTreeMap::new();
        let yeti = [CreatureStage { tree: 1801, level: 1 }];
        // Arbre 1801 au niveau 1 : 44001 (max 1), 40002 et 40042 (max 10) ; 45105 attend le niveau 10.
        for id in [44001, 40002, 40042] {
            let o = b.creature_offer(&yeti, 0, i64::MAX, &none, id);
            assert_eq!(o.status, LearnStatus::Ready, "{id}");
        }
        assert_eq!(b.creature_offer(&yeti, 0, i64::MAX, &none, 44001).maximum, 1);
        assert_eq!(b.creature_offer(&yeti, 0, i64::MAX, &none, 40002).maximum, 10);
        assert_eq!(b.creature_offer(&yeti, 0, i64::MAX, &none, 45105).status, LearnStatus::JobLevel);
        let grown = [CreatureStage { tree: 1801, level: 10 }];
        assert_eq!(b.creature_offer(&grown, 0, i64::MAX, &none, 45105).status, LearnStatus::Ready);
        assert!(b.creature_catalog(&yeti, 0, 0, &none).len() >= 20);
    }
    #[test]
    fn available_local_skill_tables_load_and_keep_starter_job_mapping() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client-data/server-data/dbc");
        if !path.join("Skill.dbc").exists() {
            return;
        }
        let b = SkillBook::open(&path).unwrap();
        assert!(b.counts().0 > 2000);
        assert!(b.counts().1 > 1000);
        let known = BTreeMap::new();
        let offer = b.offer(200, 1, 1, 4, &known, 1004);
        assert_eq!((offer.cost, offer.status), (Some(4), LearnStatus::Ready));
        assert!(offer.passive);
        assert!(b.offer(200, 1, 3, 100, &known, 1003).passive);
        assert_eq!(
            b.offer(200, 1, 3, 100, &known, 1003).status,
            LearnStatus::Prerequisite
        );
        assert_eq!(
            b.offer(200, 1, 3, 4, &BTreeMap::from([(1004, 1)]), 1003)
                .status,
            LearnStatus::Ready
        );
    }
}
