//! Compétences actives dont le client donne la formule (docs/re/skill_protocol.md §8) : dégâts à
//! cible unique (30001, 231), à coups multiples (30009, 30016, 232), de zone (30011, 261) et de
//! zone à coups multiples (30012, 263), soins 501, états 301, création d'objets 9001. Tout ce qui
//! demande une règle non établie (coût particulier, bascule, compétence liée…) est refusé.
//!
//! Les formules sont celles des info-bulles : des valeurs **avant** défense et résistance.

use std::collections::HashMap;
use std::path::Path;

use crate::dbcstore::{NamedDbc, Row, StoreError};
use crate::passives::{Held, Weapons};
use crate::states::StateBook;

pub const SUMMON: u32 = 4001;
pub const UNSUMMON: u32 = 4002;

/// `cast_range` × 12 = unités du monde [O].
pub const RANGE_UNIT: f32 = 12.0;

/// Valeurs de db_skill écrasées par l'exécutable après chargement (tables 0xe91128 et 0xe91608,
/// relues dans le binaire), limitées aux familles prises en charge : (compétence, champ, valeur).
/// Champ 1..20 = var ; 21 = delay_cooltime en secondes.
const OVERRIDES: &[(u32, u8, f32)] = &[
    (3151, 21, 40.0),
    (21304, 2, 0.2),
    (21311, 21, 15.0),
    (45101, 1, 0.4),
    (45104, 1, 0.5),
    (45106, 1, 0.5),
    (45107, 1, 0.5),
    (45111, 1, 0.6),
    (45116, 1, 1.5),
    (45117, 1, 0.6),
    (45117, 21, 60.0),
    (45120, 1, 0.5),
    (45121, 1, 1.2),
    (45125, 1, 1.0),
    (45127, 1, 1.2),
    (45135, 1, 0.5),
    (45203, 1, 1.2),
    (45206, 1, 1.2),
    (45208, 21, 25.0),
    (45210, 1, 1.3),
    (45211, 1, 1.3),
    (45217, 1, 1.3),
    (45221, 1, 1.4),
    (45222, 1, 1.3),
    (45223, 21, 30.0),
    (45227, 1, 1.4),
    (45228, 21, 15.0),
    (45315, 1, 0.4),
    (45404, 1, 0.9),
    (45416, 1, 1.1),
    (45418, 1, 1.2),
    (45419, 1, 1.0),
    (45426, 1, 0.6),
    (45428, 1, 1.2),
    (45505, 1, 1.7),
    (45516, 1, 2.0),
    (45517, 1, 1.8),
    (45518, 1, 1.7),
    (45519, 1, 1.8),
    (47016, 1, 2.7),
    (48203, 21, 300.0),
    (48208, 1, 0.35),
    (48208, 2, 0.05),
    (48209, 1, 1.2),
    (48211, 1, 0.6),
    (48212, 1, 0.6),
    (48213, 1, 0.6),
    (48214, 1, 0.5),
    (48258, 1, 0.9),
    (48259, 1, 0.439),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpellKind {
    /// att·(v1+L·v2)+v3+L·v4
    Physical,
    /// mag·(v1+L·v2)+v4+L·v5
    Magical,
    /// mag·(v1+L·v2)+v3+L·v4, plus (v5+L·v6) des PV max de la cible [D pour l'assiette].
    Heal,
    /// 301 : pose un état sur un monstre (malus) ou un joueur (bonus).
    Curse,
    Bless,
    /// 701 : état permanent du lanceur, entretenu en PM ; la même demande l'éteint.
    Toggle,
    /// 4001 / 4002 : la cible est une carte (docs/re/summon_protocol.md).
    Summon,
    Unsummon,
    /// 603 (4003 / 4004) : apprivoisement d'un monstre (docs/re/taming_protocol.md). Bonus de
    /// chance v1+L·v2 [D].
    Taming,
    /// 9001 : la créature crée des objets dans le sac de son maître (docs/re/summon_protocol.md §20).
    CreateItem,
}

/// Objets créés par une compétence 9001 et objet consommé, pour un niveau (summon_protocol.md §20).
///
/// L'info-bulle évalue trois couples (objet `v1+v2·slv`, quantité `v3+v4·slv`), (v5..v8), (v9..v12),
/// chacun affiché seulement si l'objet existe et que la quantité est non nulle [O]. Les tables ne
/// tombent juste qu'avec slv = niveau − 1 : 45901 crée 691101 « Potion de Panthère » au niveau 1 et
/// 691134 « … Niv. 2 » au niveau 2 (avec slv = niveau : « Potion de Cube », une autre créature) [D].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Creation {
    /// (objet, quantité) ; quantité 0 = couple absent.
    pub products: [(u32, u32); 3],
    /// Objet consommé dans le sac du maître et quantité ; (0, 0) = aucun.
    pub cost: (u32, u32),
}

impl Creation {
    /// Couples présents.
    pub fn items(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.products.iter().copied().filter(|p| p.1 > 0)
    }
}

/// État posé, évalué pour un niveau de compétence (§7).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StateQuote {
    pub id: u32,
    pub level: u16,
    /// Centièmes de seconde.
    pub duration: u32,
    /// Pourcentage.
    pub chance: f32,
}

#[derive(Clone, Copy, Debug)]
struct StateApply {
    id: u32,
    level: (f32, f32),
    second: (f32, f32),
    chance: (f32, f32),
}

/// Types d'animation (db_skillstage, `stage_type_id`) qui jouent les impacts de cette nature
/// (§3.4). Sans fiche, le client n'envoie pas la compétence : elle est refusée.
fn stage_plays(kind: SpellKind, stage: u16) -> bool {
    match kind {
        SpellKind::Physical | SpellKind::Magical => matches!(stage, 101 | 111 | 122 | 201 | 401 | 404 | 411 | 501 | 502),
        SpellKind::Curse => matches!(stage, 401 | 501),
        // 301 ne joue que le premier impact, 411 toute la liste à chaque acte ; l'état lui-même
        // arrive par 505.
        SpellKind::Bless => matches!(stage, 301 | 401 | 411 | 501),
        // Soins non joués (301, 401 à plusieurs cibles) : PV par 509 (`SpellQuote::heals_played`).
        SpellKind::Heal => matches!(stage, 301 | 401 | 411),
        // L'impact RESULT d'une bascule est purement visuel ; FIRE suffit à libérer le client.
        // Création : FIRE sans impact, seul le mouvement de fin est joué (skill_protocol.md §2.1) [O].
        SpellKind::Toggle | SpellKind::Summon | SpellKind::Unsummon | SpellKind::Taming | SpellKind::CreateItem => true,
    }
}

/// Entretien d'une bascule, toutes les 5 secondes (texte 1585).
pub const UPKEEP_INTERVAL: u32 = 500;
/// Durée d'un état sans fin : 505 annonce alors −1.
pub const PERMANENT: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToggleQuote {
    pub upkeep: i32,
    /// Bascules qui s'excluent, 0 = aucune [D].
    pub group: u32,
}

/// Bénéficiaires d'un soin ou d'une bénédiction, selon `target` et `is_need_target`. Le client ne
/// lit `target` que pour l'animation (§7) : le reste est au serveur, d'après les noms des
/// compétences [D] (summon_protocol.md §21).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reach {
    /// Cible de la demande (`target` 1) ; le lanceur si la compétence n'a pas de cible à choisir.
    Target,
    /// Maître de la créature qui lance (101 : « Réconfort du Maître », « Martyr »).
    Master,
    /// La créature et son maître (102 : états « Unité : … »).
    CasterAndMaster,
    /// Alliés dans un rayon (unités du monde) autour de la cible, c'est-à-dire du lanceur s'il
    /// n'y a pas de cible à choisir : 302 (rayon v6) et 521 (rayon v11) d'après l'info-bulle ;
    /// 51 (« Guérison Massive ») dans la portée de la compétence, sans cible à choisir.
    Zone { radius: f32 },
}

/// Qui en bénéficie [D, noms des colonnes] : `uf_self` (le lanceur, son maître et leurs
/// créatures), `uf_party` (le groupe et ses créatures), `uf_neutral` (les autres) ; `tf_avatar`
/// (personnages) et `tf_summon` (créatures).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Allies {
    pub reach: Reach,
    pub own: bool,
    pub party: bool,
    pub others: bool,
    pub players: bool,
    pub creatures: bool,
}

/// Zone autour de la cible principale [D pour le centre].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    /// Unités du monde.
    pub radius: f32,
    pub max_targets: u8,
}

#[derive(Clone, Debug)]
struct SpellDef {
    weapons: Weapons,
    stage: u16,
    state: Option<StateApply>,
    toggle_group: u32,
    kind: SpellKind,
    area: Option<Area>,
    /// Coups : (base, par niveau).
    hits: (f32, f32),
    self_only: bool,
    vars: [f32; 20],
    mp: (i32, i32),
    /// Secondes : (base, par niveau).
    cast: (f32, f32),
    cooldown: (f32, f32),
    group: u32,
    /// −1 = portée d'attaque.
    range: i32,
    /// `cost_item`, `cost_item_count`, `cost_item_count_per_skl` (création seulement).
    cost_item: (i32, i32, i32),
    /// Soins et bénédictions seulement.
    allies: Option<Allies>,
}

/// Compétence évaluée pour un niveau. Durées en centièmes de seconde.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpellQuote {
    pub id: u32,
    pub level: u8,
    pub kind: SpellKind,
    pub mp: i32,
    pub cast: u32,
    pub cooldown: u32,
    /// Clé de recharge : groupe commun, sinon propre à la compétence.
    pub group: u32,
    /// Unités du monde ; `None` = portée d'attaque.
    pub range: Option<f32>,
    /// Multiplicateur d'attaque (physique ou magique) et part fixe.
    pub ratio: f64,
    pub flat: f64,
    /// Part des PV max (soin).
    pub hp_ratio: f64,
    /// État posé en plus de l'effet (ou seul : 301).
    pub state: Option<StateQuote>,
    pub area: Option<Area>,
    /// Coups portés à chaque cible.
    pub hits: u8,
    /// Sans cible à choisir : le lanceur.
    pub self_only: bool,
    pub toggle: Option<ToggleQuote>,
    /// Type d'animation du client, qui commande la forme de FIRE.
    pub stage: u16,
    /// Création d'objets (9001).
    pub creation: Option<Creation>,
    /// Bénéficiaires d'un soin ou d'une bénédiction.
    pub allies: Option<Allies>,
}

impl SpellQuote {
    /// (target_count, fire_count) de FIRE pour `targets` cibles (§3.4). Ces champs commandent le
    /// nombre d'impacts joués ; `target_count` ne doit jamais dépasser le nombre d'impacts, ni
    /// être nul avec des impacts (types 121–123 : boucle sans fin du client).
    pub fn fire_counts(&self, targets: usize) -> (u8, u8) {
        let impacts = (targets * usize::from(self.hits)).min(255) as u8;
        match self.stage {
            201 | 401 | 501 | 502 => (impacts, 1),
            404 => (impacts, impacts),
            _ => (targets.min(255) as u8, 1),
        }
    }

    /// Le client joue-t-il les impacts de soin (20) de FIRE pour `targets` cibles ? Jamais sur
    /// 301, sur 401 seulement avec une cible (au-delà : types 0, 1, 2, 10, 23), toujours sur 411
    /// (§3.4) [O]. Sinon les PV passent par 509.
    pub fn heals_played(&self, targets: usize) -> bool {
        match self.stage {
            411 => true,
            401 => targets == 1,
            _ => false,
        }
    }

    /// Valeur affichée par l'info-bulle, arrondie comme elle (`int`).
    pub fn nominal(&self, power: i32, target_max_hp: i32) -> i32 {
        let v = f64::from(power) * self.ratio + self.flat + f64::from(target_max_hp) * self.hp_ratio;
        // Les coefficients sont en simple précision : ne pas perdre une unité sur 109,99999.
        (v + 1e-3).clamp(0.0, f64::from(i32::MAX)) as i32
    }
}

/// Durées admises, en centièmes : une heure pour l'incantation et les états, un jour pour la
/// recharge (créations 9001 : 64 800 − 21 600·L secondes, 12 h au niveau 1).
const MAX_CENTISECONDS: f64 = 360_000.0;
const MAX_COOLDOWN_CENTISECONDS: f64 = 8_640_000.0;

fn centiseconds((base, per): (f32, f32), level: u8, max: f64) -> Option<u32> {
    // Les colonnes dec2 ont une précision au centième : l'arrondir avant de multiplier.
    let cs = |v: f32| (f64::from(v) * 100.0).round();
    let total = cs(base) + cs(per) * f64::from(level);
    (0.0..=max).contains(&total.max(0.0)).then(|| total.max(0.0) as u32)
}

/// Colonnes qui doivent être nulles : coût, condition ou comportement non pris en charge.
const MUST_BE_ZERO: &[&str] = &[
    "cost_hp", "cost_hp_per_skl", "cost_hp_per", "cost_hp_per_skl_per", "cost_mp_per", "cost_mp_per_skl_per",
    "cost_havoc", "cost_havoc_per_skl", "cost_energy", "cost_energy_per_skl", "cost_exp", "cost_jp", "cost_item",
    "cost_item_count", "need_state_id", "need_havoc", "is_toggle", "is_corpse", "skill_enchant_link_id",
];

/// `cost_item` 100001 « Flèches Equipées » et 100002 « Potion Equipée » : objets du groupe 98 dont
/// l'info-bulle dit « Type de paramètre utilisé à l'interne seulement. Création Interdite. ». Ce que
/// le serveur d'origine consomme alors n'est pas établi (flacon du niveau ?) : compétences refusées.
const INTERNAL_COST_ITEMS: [i32; 2] = [100_001, 100_002];

/// Objets d'une création (9001) au niveau `level`, comme l'info-bulle : objet entier et positif,
/// quantité tronquée (`int`) non nulle, sinon couple absent. Aucun couple : refusée.
fn creation(d: &SpellDef, level: u8) -> Option<Creation> {
    let step = f64::from(level) - 1.0;
    let v = d.vars.map(f64::from);
    let mut c = Creation::default();
    for (k, slot) in c.products.iter_mut().enumerate() {
        let item = v[4 * k] + v[4 * k + 1] * step;
        let count = (v[4 * k + 2] + v[4 * k + 3] * step).trunc();
        if item.fract() == 0.0 && (1.0..=f64::from(i32::MAX)).contains(&item) && (1.0..=10_000.0).contains(&count) {
            *slot = (item as u32, count as u32);
        }
    }
    let (item, count, per) = d.cost_item;
    if item != 0 {
        let count = i64::from(count) + i64::from(per) * i64::from(level);
        c.cost = (u32::try_from(item).ok()?, u32::try_from(count).ok().filter(|n| (1..=10_000).contains(n))?);
    }
    c.products.iter().any(|p| p.1 > 0).then_some(c)
}

/// État de `state_id`, dont tous les effets doivent être connus et de même nature (bonus ou
/// malus) que la compétence.
fn state_of(r: Row<'_>, states: &StateBook) -> Option<(SpellKind, StateApply)> {
    let state = states.get(u32::try_from(r.int("state_id")).ok()?)?;
    let harmful = r.int("is_harmful") == 1;
    if state.harmful != harmful {
        return None;
    }
    let apply = StateApply {
        id: state.id,
        level: (r.int("state_level_base") as f32, r.float("state_level_per_skl")),
        second: (r.float("state_second"), r.float("state_second_per_level")),
        chance: (r.int("probability_on_hit") as f32, r.int("probability_inc_by_slv") as f32),
    };
    (apply.chance.0 > 0.0).then_some((if harmful { SpellKind::Curse } else { SpellKind::Bless }, apply))
}

/// Forme d'une famille : (nature, zone, coups). `flag` (v6 ou v11) non nul : règle inconnue,
/// refusée ; `max` est le nombre de cibles (999 = sans limite) [D, par analogie avec le texte
/// du type 111].
fn shape(effect: i32, v: &[f32; 20]) -> Option<(SpellKind, Option<Area>, (f32, f32))> {
    let var = |n: usize| v[n - 1];
    let area = |radius: f32, flag: f32, max: f32| {
        let ok = flag == 0.0 && (1.0..=50.0).contains(&radius) && max.fract() == 0.0 && (1.0..=999.0).contains(&max);
        ok.then(|| Area { radius: radius * RANGE_UNIT, max_targets: max.min(50.0) as u8 })
    };
    let one = (1.0, 0.0);
    Some(match effect {
        30001 => (SpellKind::Physical, None, one),
        30009 | 30016 => (SpellKind::Physical, None, (var(5), var(6))),
        30011 => (SpellKind::Physical, Some(area(var(5), var(6), var(7))?), one),
        30012 => (SpellKind::Physical, Some(area(var(5), var(6), var(7))?), (var(8), var(9))),
        231 => (SpellKind::Magical, None, one),
        232 if (10..=12).all(|n| var(n) == 0.0) => (SpellKind::Magical, None, (var(7), var(8))),
        261 if (7..=9).all(|n| var(n) == 0.0) => (SpellKind::Magical, Some(area(var(10), var(11), var(12))?), one),
        263 => (SpellKind::Magical, Some(area(var(10), var(11), var(12))?), (var(7), var(8))),
        // 521 : même formule que 501, aux alliés dans le rayon v11 (`reach`).
        501 | 521 => (SpellKind::Heal, None, one),
        _ => return None,
    })
}

/// Bénéficiaires d'un soin ou d'une bénédiction (`Reach`). `zone` : rayon de la formule (302,
/// 521), en unités de la table. Autres codes de `target` (3, 4, 6, 21, 31, 32…) : refusés.
fn reach(r: Row<'_>, zone: Option<f32>) -> Option<Reach> {
    let chosen = match r.int("is_need_target") {
        0 => false,
        1 => true,
        _ => return None,
    };
    let radius = |units: f32| (1.0..=50.0).contains(&units).then_some(Reach::Zone { radius: units * RANGE_UNIT });
    Some(match (r.int("target"), zone) {
        (1, None) => Reach::Target,
        (2, Some(units)) => radius(units)?,
        (51, units) if !chosen => radius(units.unwrap_or(r.int("cast_range") as f32))?,
        (101, None) => Reach::Master,
        (102, None) if !chosen => Reach::CasterAndMaster,
        _ => return None,
    })
}

fn definition(r: Row<'_>, states: &StateBook, stages: &HashMap<u32, u16>) -> Option<SpellDef> {
    let id = u32::try_from(r.id()).ok()?;
    // `is_passive` et `is_physical_act` sont inversés dans le schéma : 1 = active, 1 = magique.
    if r.int("is_valid") != 1 || r.int("is_passive") != 1 {
        return None;
    }
    let vars: [f32; 20] = std::array::from_fn(|i| r.float(&format!("var{}", i + 1)));
    let mut state = None;
    let (mut area, mut hits) = (None, (1.0, 0.0));
    // Rayon d'un soin ou d'une bénédiction de zone, en unités de la table.
    let mut zone = None;
    let kind = match (id, r.int("effect_type")) {
        // Les états supplémentaires (v1..v5) ne sont pas pris en charge.
        (_, 301) if vars[..5].iter().all(|v| *v == 0.0) => {
            let (kind, apply) = state_of(r, states)?;
            state = Some(apply);
            kind
        }
        // Bénédiction de zone : rayon v6 (§8.2) ; v7 n'est pas lu par l'info-bulle [?]. Les malus
        // de zone (302 nuisible) restent refusés.
        (_, 302) if vars[..5].iter().all(|v| *v == 0.0) && r.int("is_harmful") == 0 => {
            let (kind, apply) = state_of(r, states)?;
            state = Some(apply);
            zone = Some(vars[5]);
            kind
        }
        // Autres états (v4, v5…) non pris en charge ; v3 ne concerne que l'amélioration.
        (_, 701) if vars[3..].iter().all(|v| *v == 0.0) && r.int("is_toggle") == 1 => {
            state = Some(state_of(r, states)?.1);
            SpellKind::Toggle
        }
        (SUMMON, 601) => SpellKind::Summon,
        (UNSUMMON, 602) => SpellKind::Unsummon,
        (_, 603) => SpellKind::Taming,
        // Couples au-delà de v12 : aucune lecture dans le client.
        (_, 9001) if vars[12..].iter().all(|v| *v == 0.0) && r.int("state_id") == 0 => SpellKind::CreateItem,
        (_, effect) => {
            let kind;
            (kind, area, hits) = shape(effect, &vars)?;
            if effect == 521 {
                zone = Some(vars[10]);
            }
            if r.int("state_id") != 0 {
                state = Some(state_of(r, states)?.1);
            }
            kind
        }
    };
    let stage = *stages.get(&id)?;
    if !stage_plays(kind, stage) {
        return None;
    }
    let mut self_only = false;
    let mut allies = None;
    if !matches!(kind, SpellKind::Summon | SpellKind::Unsummon) {
        let harmful = !matches!(kind, SpellKind::Heal | SpellKind::Bless | SpellKind::Toggle | SpellKind::CreateItem);
        // Sans cible à choisir (§5.3) : la demande vise le lanceur.
        self_only = !harmful && r.int("is_need_target") == 0;
        let toggle = kind == SpellKind::Toggle;
        let creation = kind == SpellKind::CreateItem;
        let beneficial = matches!(kind, SpellKind::Heal | SpellKind::Bless);
        if beneficial {
            let flag = |c: &str| r.int(c) == 1;
            allies = Some(Allies {
                reach: reach(r, zone)?,
                own: flag("uf_self"),
                party: flag("uf_party"),
                others: flag("uf_neutral"),
                players: flag("tf_avatar"),
                creatures: flag("tf_summon"),
            });
        }
        // Une création peut consommer un objet du sac (`cost_item`, `cost_item_count`).
        let free = |c: &str| (toggle && c == "is_toggle") || (creation && c.starts_with("cost_item"));
        let supported = MUST_BE_ZERO.iter().all(|c| free(c) || (r.float(c) == 0.0 && r.int(c) == 0))
            && !(creation && (INTERNAL_COST_ITEMS.contains(&r.int("cost_item")) || !self_only))
            && (!toggle || self_only)
            && (beneficial || r.int("target") == 1 || (area.is_some() && r.int("target") == 2))
            && (self_only || r.int("is_need_target") == 1)
            && r.int("is_harmful") == i32::from(harmful)
            && (area.is_none() || (r.int("uf_self") == 0 && r.int("tf_monster") == 1))
            && allies.is_none_or(|a: Allies| a.players || a.creatures);
        if !supported {
            return None;
        }
    }
    let mut def = SpellDef {
        weapons: Weapons::of(r),
        stage,
        state,
        toggle_group: r.int("toggle_group").max(0) as u32,
        kind,
        area,
        hits,
        self_only,
        vars,
        mp: (r.int("cost_mp"), r.int("cost_mp_per_skl")),
        cast: (r.float("delay_cast"), r.float("delay_cast_per_skl")),
        cooldown: (r.float("delay_cooltime"), r.float("delay_cooltime_per_skl")),
        group: r.int("cool_time_group_id").max(0) as u32,
        range: r.int("cast_range"),
        cost_item: if kind == SpellKind::CreateItem {
            (r.int("cost_item"), r.int("cost_item_count"), r.int("cost_item_count_per_skl"))
        } else {
            (0, 0, 0)
        },
        allies,
    };
    for (_, field, value) in OVERRIDES.iter().filter(|o| o.0 == id) {
        match field {
            21 => def.cooldown.0 = *value,
            n => def.vars[usize::from(*n) - 1] = *value,
        }
    }
    def.vars.iter().all(|v| v.is_finite()).then_some(def)
}

#[derive(Clone, Debug, Default)]
pub struct SpellBook {
    spells: HashMap<u32, SpellDef>,
}

impl SpellBook {
    pub fn open(dbc_dir: &Path, states: &StateBook) -> Result<Self, StoreError> {
        let table = NamedDbc::open(dbc_dir, "skill")?;
        let stages = NamedDbc::open(dbc_dir, "skillstage")?;
        let stages: HashMap<u32, u16> =
            stages.rows().filter_map(|r| Some((u32::try_from(r.id()).ok()?, u16::try_from(r.int("stage_type_id")).ok()?))).collect();
        Ok(Self { spells: table.rows().filter_map(|r| Some((u32::try_from(r.id()).ok()?, definition(r, states, &stages)?))).collect() })
    }

    pub fn len(&self) -> usize {
        self.spells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.spells.is_empty()
    }

    /// Arme exigée par la compétence (§5.2).
    pub fn weapon_fits(&self, id: u32, held: Held) -> bool {
        self.spells.get(&id).is_some_and(|d| d.weapons.fits(held))
    }

    pub fn quote(&self, id: u32, level: u8) -> Option<SpellQuote> {
        let d = self.spells.get(&id)?;
        if level == 0 || level > 50 {
            return None;
        }
        let l = f64::from(level);
        let v = d.vars.map(f64::from);
        let hits = (d.hits.0 + d.hits.1 * f32::from(level) + 1e-4).trunc();
        let hits = (1.0..=20.0).contains(&hits).then_some(hits as u8)?;
        let (ratio, flat, hp_ratio) = match d.kind {
            SpellKind::Physical => (v[0] + l * v[1], v[2] + l * v[3], 0.0),
            SpellKind::Magical => (v[0] + l * v[1], v[3] + l * v[4], 0.0),
            SpellKind::Heal => (v[0] + l * v[1], v[2] + l * v[3], v[4] + l * v[5]),
            SpellKind::Taming => (v[0] + l * v[1], 0.0, 0.0),
            _ => (0.0, 0.0, 0.0),
        };
        let state = match d.state {
            None => None,
            Some(s) => {
                let value = s.level.0 + (s.level.1 * f32::from(level) + 1e-4).trunc();
                let duration = match d.kind {
                    SpellKind::Toggle => PERMANENT,
                    _ => centiseconds(s.second, level, MAX_CENTISECONDS).filter(|d| *d > 0)?,
                };
                let chance = s.chance.0 + s.chance.1 * f32::from(level);
                // Niveau 0 = retrait côté client : un tel état ne peut pas être posé.
                let value = (1.0..=10_000.0).contains(&value).then_some(value as u16)?;
                Some(StateQuote { id: s.id, level: value, duration, chance })
            }
        };
        let toggle = (d.kind == SpellKind::Toggle)
            .then(|| ToggleQuote { upkeep: (v[0] + l * v[1]).clamp(0.0, 1e6) as i32, group: d.toggle_group });
        let creation = match d.kind {
            SpellKind::CreateItem => Some(creation(d, level)?),
            _ => None,
        };
        Some(SpellQuote {
            toggle,
            creation,
            id,
            level,
            kind: d.kind,
            mp: d.mp.0.saturating_add(d.mp.1.saturating_mul(i32::from(level))).max(0),
            cast: centiseconds(d.cast, level, MAX_CENTISECONDS)?,
            cooldown: centiseconds(d.cooldown, level, MAX_COOLDOWN_CENTISECONDS)?,
            group: if d.group != 0 { d.group } else { 0x8000_0000 | id },
            range: (d.range >= 0).then(|| d.range as f32 * RANGE_UNIT),
            ratio,
            flat,
            hp_ratio,
            state,
            area: d.area,
            hits,
            self_only: d.self_only,
            stage: d.stage,
            allies: d.allies,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vraies tables converties, si présentes (non publiées).
    #[test]
    fn real_skills_follow_the_client_formulas() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client-data/server-data/dbc");
        let states = StateBook::open(&dir).unwrap_or_default();
        let Ok(book) = SpellBook::open(&dir, &states) else { return };
        assert!(book.len() > 40, "{}", book.len());
        // 3603 Peau Fragile : état 5005, niveau = niveau de compétence, 30 s.
        let q = book.quote(3603, 2).unwrap();
        assert_eq!((q.kind, q.state.map(|s| (s.id, s.level, s.duration))), (SpellKind::Curse, Some((5005, 2, 3000))));
        // 3222 Eau Régénératrice : niveau d'état 28 par niveau.
        assert_eq!(book.quote(3222, 1).and_then(|q| q.state).map(|s| (s.level, s.duration)), Some((28, 1600)));
        // 2001 Frappe Centrée : att·(0,795+0,12·L)+0+L·103,5 ; portée d'attaque ; instantanée.
        let q = book.quote(2001, 2).unwrap();
        assert_eq!((q.kind, q.mp, q.cast, q.cooldown, q.range), (SpellKind::Physical, 36, 0, 1000, None));
        assert_eq!(q.nominal(100, 0), (100.0_f64 * 1.035 + 207.0) as i32);
        // 3011 Éclat de Lumière : mag·(0,9+0,05·L)+0+L·15 … portée 16 × 12.
        let q = book.quote(3011, 1).unwrap();
        assert_eq!((q.kind, q.mp, q.cast, q.cooldown, q.group, q.range), (SpellKind::Magical, 12, 50, 80, 107, Some(192.0)));
        assert_eq!(q.nominal(100, 0), (100.0_f64 * 0.95 + 15.0) as i32);
        // 3202 Soins : mag·(0,2+0,024·L)+80+L·140 + 0,15 %·L des PV max.
        let q = book.quote(3202, 1).unwrap();
        assert_eq!((q.kind, q.cast), (SpellKind::Heal, 250));
        assert_eq!(q.nominal(100, 1000), 243);
        // 2032 Triple Assaut : 2,9 + 0,1·L coups ; 2043 : coups et étourdissement.
        assert_eq!(book.quote(2032, 1).map(|q| q.hits), Some(3));
        assert_eq!(book.quote(2043, 1).map(|q| (q.hits, q.state.map(|s| s.id))), Some((3, Some(6006))));
        // 2063 : zone de 5 × 12, 10 cibles. 2053 (v6 = 1) et 3025 (v11 = 1) : règle inconnue.
        assert_eq!(book.quote(2063, 1).and_then(|q| q.area), Some(Area { radius: 60.0, max_targets: 10 }));
        assert!(book.quote(2053, 1).is_none() && book.quote(3025, 1).is_none());
        // 3427 Enchantement d'Arme : bascule du groupe 4, 1 + 2·L PM par 5 s… refusée (second état v4) ;
        // 3426 : feu, 1 + 1·L PM.
        let q = book.quote(3426, 2).unwrap();
        assert_eq!((q.kind, q.toggle, q.state.map(|s| s.duration)), (SpellKind::Toggle, Some(ToggleQuote { upkeep: 3, group: 4 }), Some(PERMANENT)));
        assert!(q.self_only && book.quote(3427, 1).is_none());
        // 3201 : sans cible à choisir, sur soi.
        assert!(book.quote(3201, 1).unwrap().self_only);
        // Forme de FIRE : coups d'arme (122) par vagues de cibles, sorts (401) un acte par impact.
        let q = book.quote(2032, 1).unwrap();
        assert_eq!((q.stage, q.fire_counts(1)), (122, (1, 1)));
        assert_eq!((q.hits, SpellQuote { stage: 401, ..q }.fire_counts(4), SpellQuote { stage: 404, ..q }.fire_counts(2)), (3, (12, 1), (6, 6)));
        assert_eq!(SpellQuote { stage: 501, ..q }.fire_counts(100), (255, 1));
        // 45127 et 45116 (zone) : v1 surchargé par l'exécutable. 2501 : refusée.
        if let (Some(a), Some(b)) = (book.quote(45116, 1), book.quote(45116, 2)) {
            assert!((2.0 * a.ratio - b.ratio - 1.5).abs() < 1e-3 && a.area.is_some());
        }
        if let (Some(a), Some(b)) = (book.quote(45127, 1), book.quote(45127, 2)) {
            assert!((2.0 * a.ratio - b.ratio - 1.2).abs() < 1e-3, "v1 surchargé");
        }
        assert!(book.quote(2501, 1).is_none());
        // Invocation : 8,8 s − 0,8 s par niveau ; 60 + 20 PM par niveau.
        let q = book.quote(SUMMON, 1).unwrap();
        assert_eq!((q.kind, q.cast, q.mp, q.cooldown), (SpellKind::Summon, 800, 80, 1000));
        assert_eq!(book.quote(SUMMON, 11).unwrap().cast, 0);
        assert_eq!(book.quote(UNSUMMON, 1).map(|q| (q.cast, q.mp)), Some((50, 5)));
        assert!(book.quote(2001, 0).is_none() && book.quote(2001, 51).is_none());
        // Apprivoisement 4003 : 5 s, 80 + 20 PM par niveau, portée 20 × 12, bonus 0,06 + 0,03·L.
        let q = book.quote(4003, 2).unwrap();
        assert_eq!((q.kind, q.cast, q.mp, q.cooldown, q.range, q.self_only), (SpellKind::Taming, 500, 120, 100, Some(240.0), false));
        assert!((q.ratio - 0.12).abs() < 1e-6);
        assert_eq!(book.quote(4004, 1).map(|q| (q.kind, q.cast, q.mp)), Some((SpellKind::Taming, 150, 0)));
        // 45801 Création : Croc de Panthère : 5 s, 1 000 PM, recharge 64 800 − 21 600·L s, sur la créature.
        let q = book.quote(45801, 1).unwrap();
        assert_eq!((q.kind, q.cast, q.mp, q.cooldown, q.self_only), (SpellKind::CreateItem, 500, 1000, 4_320_000, true));
        assert_eq!(q.creation, Some(Creation { products: [(691201, 1), (0, 0), (0, 0)], cost: (0, 0) }));
        assert_eq!(book.quote(45801, 2).map(|q| q.cooldown), Some(2_160_000));
        // 48160 : vrai objet consommé (800102 « Flacon Vide Niv. 1 »), objet 691134 + 33·(L − 1).
        let c = |level| book.quote(48160, level).and_then(|q| q.creation).map(|c| (c.products[0], c.cost));
        assert_eq!((c(1), c(2)), (Some(((691134, 1), (800102, 1))), Some(((691167, 1), (800102, 1)))));
        // Potions à « Potion Equipée » (100002, paramètre interne) : refusées.
        assert!(book.quote(45901, 1).is_none() && book.quote(45928, 1).is_none());
        // Soins et bénédictions (summon_protocol.md §21). 48237 Faim de Loup (102) : la créature
        // et son maître, « soi » seulement.
        let (kind, a) = book.quote(48237, 1).and_then(|q| Some((q.kind, q.allies?))).unwrap();
        assert_eq!((kind, a.reach, a.own, a.party, a.others), (SpellKind::Bless, Reach::CasterAndMaster, true, false, false));
        // 45710 Stimulation : Vitalité (302, étape 301) : zone de 10 × 12 autour de la créature.
        let q = book.quote(45710, 1).unwrap();
        assert_eq!((q.kind, q.stage, q.self_only), (SpellKind::Bless, 301, true));
        assert_eq!(q.allies.map(|a| (a.reach, a.party, a.others)), Some((Reach::Zone { radius: 120.0 }, true, false)));
        // 4201 Soins de Créature : une créature seulement ; 45108 Prière : joueur ou créature.
        let a = book.quote(4201, 1).and_then(|q| q.allies).unwrap();
        assert_eq!((a.reach, a.players, a.creatures), (Reach::Target, false, true));
        assert_eq!(book.quote(45108, 1).and_then(|q| q.allies).map(|a| (a.players, a.creatures)), Some((true, true)));
        // 63204 Guérison Massive (51, étape 411) : portée de 30 × 12 autour du lanceur, soins joués.
        let q = book.quote(63204, 1).unwrap();
        assert_eq!((q.kind, q.self_only, q.allies.map(|a| a.reach), q.heals_played(5)), (SpellKind::Heal, true, Some(Reach::Zone { radius: 360.0 }), true));
        // 48225 Bubulle (102, étape 401) : deux soignés, impacts de soin non joués.
        let q = book.quote(48225, 1).unwrap();
        assert_eq!((q.allies.map(|a| a.reach), q.heals_played(1), q.heals_played(2)), (Some(Reach::CasterAndMaster), true, false));
        // Refusées : matériau de créature consommé (46005 Hymne à la Vie, 46021), état d'un genre
        // non pris en charge (45131 Réconfort du Maître).
        assert!([46005, 46021, 45131].iter().all(|id| book.quote(*id, 1).is_none()));
    }

    fn create_def(vars: &[f32], cost_item: (i32, i32, i32)) -> SpellDef {
        let mut v = [0.0; 20];
        v[..vars.len()].copy_from_slice(vars);
        SpellDef {
            weapons: Weapons::default(),
            stage: 0,
            state: None,
            toggle_group: 0,
            kind: SpellKind::CreateItem,
            area: None,
            hits: (1.0, 0.0),
            self_only: true,
            vars: v,
            mp: (1000, 0),
            cast: (5.0, 0.0),
            cooldown: (64_800.0, -21_600.0),
            group: 0,
            range: 1,
            cost_item,
            allies: None,
        }
    }

    #[test]
    fn creation_follows_the_item_numbering() {
        // Niveau 1 : objet de base ; niveau 2 : celui de 33 rangs plus loin (« … Niv. 2 »).
        let d = create_def(&[691_101.0, 33.0, 1.0, 0.0], (800_102, 1, 0));
        assert_eq!(creation(&d, 1), Some(Creation { products: [(691_101, 1), (0, 0), (0, 0)], cost: (800_102, 1) }));
        assert_eq!(creation(&d, 2).map(|c| c.products[0]), Some((691_134, 1)));
        // Couple sans quantité ou objet fractionnaire : absent, comme dans l'info-bulle.
        let d = create_def(&[691_201.0, 0.0, 1.0, 0.0, 691_202.0, 0.0, 0.0, 0.0, 1.5, 0.0, 2.0, 0.0], (0, 0, 0));
        assert_eq!(creation(&d, 1).map(|c| c.items().collect::<Vec<_>>()), Some(vec![(691_201, 1)]));
        // Aucun objet, ou quantité consommée négative : refusée.
        assert_eq!(creation(&create_def(&[0.0, 0.0, 1.0], (0, 0, 0)), 1), None);
        assert_eq!(creation(&create_def(&[691_201.0, 0.0, 1.0], (800_102, -1, 0)), 1), None);
        // Recharge de 12 h au niveau 1 : admise (plafond d'un jour), incantation inchangée.
        let book = SpellBook { spells: HashMap::from([(45_801, create_def(&[691_201.0, 0.0, 1.0], (0, 0, 0)))]) };
        let q = book.quote(45_801, 1).unwrap();
        assert_eq!((q.kind, q.cast, q.cooldown, q.creation.map(|c| c.products[0])), (SpellKind::CreateItem, 500, 4_320_000, Some((691_201, 1))));
    }
}
