# Invocations (créatures du Summoner) — client Rappelz NoLimits (SFrame.exe)

Analyse **statique** (Ghidra 12.1.4 via REA) de `Rappelz NoLimits\SFrame.exe`, PE x86,
SHA-256 `27f42fc8f6b08df8c239640b938d601aeaebb7b3db0c89fc47755325a98a410d`. SFrame.exe n'a jamais été exécuté.
Complète `network_protocol.md` §8 (ENTER) et §9 (gameplay) ; conventions reprises de `quest_protocol.md`.

Conventions :
- **Offsets = offsets paquet** (en-tête TS_MESSAGE de 7 octets inclus : `u32 size, u16 id, u8 checksum`).
- Objets internes `SMSG_*` / `SIMSG_*` : « kind » à objet+4, **offset SMSG = offset paquet + 0x0c** (les champs
  utiles commencent à SMSG+0x13 = paquet+7).
- `[O]` = lu dans le code (adresse citée) ou mesuré sur le fichier ; `[D]` = déduit (nom, sens, enchaînement non
  observé directement) ; `[?]` = inconnu.
- **Taille** d'un paquet S→C = dernier octet lu par le parseur + 1 (le parseur FUN_00a2fed0 ne contrôle pas la
  taille annoncée) ; taille C→S = valeur écrite dans `size` par le constructeur.
- `rec+xx` = offset dans l'enregistrement **db_creature.rdb** (942 o., §7) ; `slot+xx` = offset dans le
  gestionnaire **SCreatureSlotMgr** (UIInstance+0x260, voir `../SFRAME_STAT_ROUTING_RE.md`).
- Handles : `card_handle` = handle de l'**objet carte** (item) dans l'inventaire ; `summon_handle` = handle de la
  **créature** (objet monde de type 4), attribué par le serveur et connu du client avant l'invocation.

Evidence IDs REA principaux :

| Contenu | Evidence ID |
|---|---|
| Parseur S→C FUN_00a2fed0 (cases 0x12d–0x142, 0x1fd, 0x202, 0x3ea, 0x3eb, 0x11f) | `ev_a43ed3815bdf077a8526f96971dbd62efd47c6f218cf1ed61715c0d55aa81686` |
| Assembleur du gestionnaire jeu FUN_006d2e60 (envois 303 / 323 / 324 / 452) | `ev_205114af9075fad59a94fbc8062556a54df0ae8918a8bce6f8d30dbfb5d086c3` |
| Envois isolés FUN_006c9420 (303), FUN_006d09a0 (323), FUN_006d0940 (452) | `ev_c536c5de47854d20eaf4184be7c2565ded368583d2ac29f3b85eff4c8af20c2f` |
| ENTER summon/pet FUN_006a9430 / FUN_006aab90, monture FUN_006afa10 / FUN_006b0e70, SCreatureSlotMgr FUN_0070ffd0 / FUN_007102f0 / FUN_00711b30 | `ev_0113bd92f0b6ccd0ecac6146c9cd1b4bb7ab043c63d582c367eaa35933f91330` |
| ENTER synthétique d'invocation FUN_006ae3a0, fenêtre invocation simple FUN_00773cf0 | `ev_926da516eb77810b2f4a9af2655ad65899ca4c3d559e7693b5bb9f734a4162c8` |
| Carte sélectionnée FUN_00711bc0, lookup créature FUN_006acb90, slots FUN_00710820 / FUN_007108f0 | `ev_4cd8487a0de4aa5eb00fa2bebc3be83015751e2707da204998b0eae1022fbe2a` |
| Prédicats / mises à jour FUN_00710be0, FUN_00710ab0, FUN_00710a00, FUN_00711250, FUN_00710f50 | `ev_20e34a35519eaad22923d3d19d3135a41be2464b002883b809f50004a512801d` |
| Action skill 4001/4002 FUN_0079c590, contrôle FUN_006d1cc0 | `ev_f81b1d7a1adb358e0b6a2ea64975f30105198012e18b3ad9edb7f468233e61f3` |
| Construction de l'action FUN_006d8d40 | `ev_0a158c2161599cbf56ef4b1be2456dbbc1376a91abc12593b8cbe14a76891c11` |
| Ctors SGameLocalCreature FUN_00969b90 / SGameOtherCreature FUN_00974ed0 | `ev_c0a867c2594b54ee7b38f2c9b081c2b4e08889af6834c8856b5fa44d72f5f11c` |
| Ctor SGameCreature FUN_00963e10 (vitesses, échelle) | `ev_8814dfc4710e2de7128c26dc52970d5a6d40393b1af4391570e8c94ddf9e5535` |
| Chargeurs db_creature FUN_00660a40 et db_SummonExp (×4) | `ev_0905d27e2673c70f262b5ce45a52c14081fccc9ecbd0b834d2e1e51c7a08aa7b` |
| Chaînes « db_creature » / « db_summon » ; xrefs | `ev_5221277f977e5e9a4db71e9259d0e78c3b513a07f7a7b9a1e84f1d7a6c2588bf` / `ev_c9a97399c601fd8b1712624d103d267149ca0c3e9cbfa77a4bd639a301dd89d2` / `ev_7fbc24e18d9e2c4b2f8c96c1824b9f3d02dcd42dbba0c23cbb827c515e490fa1` / `ev_c9bef05c806bea6fe0ce911f1977bdf7b4c6c085ae5e398491ca20f5850eaa0e` |
| Appelants de FUN_006acb90 (68) | `ev_952b643e4055a693e6f3cc89c9fd612788115905d393c95a07e03a5a8e68863a` |
| Lecteurs de champs créature (lot 1 : icônes, rang, évolution, vitesses, modèle…) | `ev_b574855273ba5d03fbb9ff4e59157952662457cdcddaebdf1b4039cecf53f09f` |
| Lecteurs de champs créature (lot 2 : fiche carte, info-bulle, espèce, carte…) | `ev_106e464e87367950f78a8d938086b5bf2178984b5b89087a7bffbc411038fb5d` |
| SummonExp : getter FUN_00648260 / niveau depuis EXP FUN_006481b0 (assembleur) | `ev_feb3e89350cd7d21a20a14850558fe2281e415226bc99b01ffdf669b8e3acbf6` / `ev_cb4603a5e73b775b1c42ecbf5db17160bb7000954f765807a153c71c549791ee` |
| Ferme à créatures FUN_0088ee30 (plafonds de niveau par stade) | `ev_967665c125f065a4f19d10118e328bb056ecf496b67d6fd575b7b3cfd9715d09` |
| UseOrEquipItem FUN_0079b9a0 (ACT_CREATURE_USE = objet utilisé sur une créature) | `ev_31f5e0d9fa5fe9d80e6c1eb414bce8dd08b4b99d7472eb62ce5ea86cbf1a641b` |

## 1. Vue d'ensemble des paquets

| Paquet | ID | Dir | Taille | Corps (offsets paquet) | Fonction / effet client |
|---|---|---|---|---|---|
| TS_SC_ADD_SUMMON_INFO | 301 | S→C | **46** | +7 u32 card_handle ; +0xb u32 summon_handle ; +0xf char[19] name ; +0x22 i32 code ; +0x26 i32 level ; +0x2a i32 sp | kind 0x23 → FUN_006d2e60 + FUN_0070ffd0 : crée/met à jour la fiche de créature (§2) [O] |
| TS_SC_REMOVE_SUMMON_INFO | 302 | S→C | 11 | +7 u32 card_handle | kind 0x24 : retire l'entrée et la fiche dont card_handle correspond (FUN_007102f0) [O] |
| TM_EQUIP_SUMMON | 303 | S→C | 32 | +7 u8 open_dialog [D nom] ; +8 u32 card_handle[6] | kind 0x25 → FUN_00711b30 : copie les 6 handles dans slot+0x1c..+0x33 (formation) ; l'octet +7 n'est pas lu par ce consommateur [O] |
| TM_EQUIP_SUMMON | 303 | C→S | 32 | +7 u8 = 0 (toujours) ; +8 u32 card_handle[6] | FUN_006d2e60 kind 0x419 (0x6d55c0) et FUN_006c9420 : nouvelle formation [O] |
| TS_CS_SUMMON | 304 | C→S | — | — | **aucun constructeur trouvé** (§5) : l'invocation passe par TS_CS_SKILL 4001 [O absence, voir limites] |
| TS_SC_UNSUMMON | 305 | S→C | 11 | +7 u32 summon_handle | kind 0x27 (monde FUN_006b2130) : si l'objet existe et est de type 4, FX 0x13cb, marque obj+0x5e4 = 1 [O] |
| TS_SC_UNSUMMON_NOTICE | 306 | S→C | 15 | +7 u32 summon_handle [D] ; +0xb u32 (délai ?) [D] | kind 0x28 ; consommateur non identifié [O parse] |
| TS_SC_SUMMON_EVOLUTION | 307 | S→C | **38** | +7 u32 card_handle [D] ; +0xb u32 summon_handle ; +0xf char[19] name ; +0x22 i32 code (nouvelle forme) | kind 0x29 (monde) : FX 0x13cb sur l'objet summon_handle s'il existe [O] ; la fiche n'est mise à jour que par un 301 (§16) |
| TS_SC_TAMING_INFO | 310 | S→C | 16 | +7 u8 mode ; +8 u32 tamer_handle [D] ; +0xc u32 target_handle | kind 0x2e (monde) : mode 0 = début (drapeau monde+0x128), 1, 2/3 = fin (FX + IHM) [O branches, D sens] |
| (sans nom TM_) | 311 | S→C | 11 | +7 u32 | écrit directement dans `[DAT_00ed0998]+0x11f4` (pas d'objet SMSG) [O] ; sens [?] |
| TS_SC_MOUNT_SUMMON | 320 | S→C | **24** | +7 u32 handle (cavalier) ; +0xb u32 summon_handle ; +0xf f32 x ; +0x13 f32 y ; +0x17 u8 success | kind 0x4d → FUN_006afa10 (monde) + message 0x168 si joueur local [O] |
| TS_SC_UNMOUNT_SUMMON | 321 | S→C | 16 | +7 u32 handle ; +0xb u32 summon_handle ; +0xf u8 flag | kind 0x4e → FUN_006b0e70 + message 0x169 si joueur local [O] ; `flag` non lu par ces deux handlers |
| TS_SC_SHOW_SUMMON_NAME_CHANGE | 322 | S→C | 11 | +7 u32 summon_handle | kind 0x67 → FUN_00760c80 : ouvre la saisie du nouveau nom (§15) [O] |
| TS_CS_CHANGE_SUMMON_NAME | 323 | C→S | **26** | +7 char[19] name (sans handle) | FUN_006d2e60 kind 0x46d (0x6d634c) et FUN_006d09a0 [O] |
| TS_CS_GET_SUMMON_SETUP_INFO | 324 | C→S | **8** | +7 u8 = 1 si la fenêtre 0x2c n'est pas ouverte (FUN_009b68a0(0x2c) == 0) | FUN_006d2e60 kind 0x3a, chaîne `req_summon_formation` (0x6d3601) [O] ; réponse attendue : 303 [D] |
| TS_SC_SKILL_LEVEL_LIST | 451 | S→C | 9 + 5n | +7 u16 n ; n × {i32 skill_id, u8 level} | kind 0xb2 → FUN_0075c790 : liste du dos de la carte (§18) [O format, D id] |
| TS_CS_SUMMON_CARD_SKILL_LIST | 452 | C→S | 11 | +7 u32 card_handle | FUN_006d2e60 kind 0x4e1 (0x6d6490) et FUN_006d0940, bouton `button_flip` FUN_0075cdd0 (§18) [O] |

Le **corps de 301 et 307 est identique jusqu'à +0x25** (le parseur réutilise le même schéma de copie,
16 + 2 + 1 octets pour le nom). La chaîne `name` est copiée telle quelle (19 octets, NUL inclus) [O].

## 2. Fiches de créature : SCreatureSlotMgr [O]

Le gestionnaire (UIInstance+0x260) tient **deux structures alimentées par 301** :
- liste `mgr+0xc..+0x10` d'entrées de 0x28 o. : `{card_handle, summon_handle, name[20], code, level, sp}`
  (FUN_006d2e60 case 0x23) ;
- vecteur `slot+0x3c..+0x40` de fiches de 0x180 o. (FUN_0070ffd0) : copie du SMSG (fiche[0]), puis
  `+0x20 level`, `+0x48 sp`, `+0x4c name` (SimpleString), `+0x64 code`, `+0x68 card_handle`.
  **Clé = summon_handle** (SMSG+0x17 = paquet+0xb) : un second 301 avec le même summon_handle met la fiche à jour.
- `slot+0x1c..+0x33` : `card_handle[6]` de la **formation** (303) ; FUN_007108f0(i) les rend, FUN_00710820(i)
  rend le summon_handle de la fiche dont card_handle = formation[i].
- `slot+0x8` : **carte sélectionnée** ; `slot+0xc` / `+0x10` : son summon_handle (FUN_00711bc0, SIMSG kind 0x41a).
- `slot+0x34`, `slot+0x38` : deux emplacements « invoqué » ; FUN_00710a00 rend leur nombre (0..2) [O] ;
  écrivain non identifié [?].

Mises à jour appliquées **par summon_handle** (FUN_00710be0 = « handle connu dans les fiches ») dans
FUN_006d2e60 [O] ; ces paquets n'exigent donc pas que la créature soit invoquée :

| Paquet | ID | Champs utilisés pour une créature | Fonction |
|---|---|---|---|
| TS_SC_LEVEL_UPDATE | 1002 | +7 handle ; +0xb level (fiche+0x20, puis recalcul EXP) ; +0xf job_level ignoré | FUN_00711250 → FUN_00710d30 |
| TS_SC_EXP_UPDATE | 1003 | +7 handle ; +0xb i64 exp ; +0x13 i64 jp | FUN_00710ef0 / FUN_007111f0 |
| TS_SC_HPMP | 509 | +7 handle ; +0xf hp (fiche+0x30) ; +0x13 max_hp ; +0x1b mp ; +0x1f max_mp | FUN_00710f50 / FUN_00711300 / FUN_007112b0 / FUN_00711350 |
| TS_SC_SP | 514 | +7 handle ; +0xb i16 sp | FUN_00711400 |
| TS_SC_ITEM_WEAR_INFO | 287 | +7 item_handle ; +0xb wear_position ; +0xd target_handle ≠ joueur → équipement de créature | FUN_00711120 |
| TS_SC_STAT_INFO | 1000 | appliqué aux données de l'objet `handle` (FUN_00940f90, tout type) ; fenêtres créature 0x31/0x32 seulement si FUN_00710ab0 : fiche trouvée **et** card_handle présent dans la formation | voir `../SFRAME_STAT_ROUTING_RE.md` |

Barre d'EXP (FUN_00710d30) : `base = SummonExp(level−1)`, `next = SummonExp(level)`,
fiche+0x70 = base, fiche+0x78 = next − base, fiche+0x80 = exp − base (§8 ; offsets rectifiés au §14, relatifs à fiche+0x20 : +0x50 / +0x58 / +0x60) [O]. Le stade d'évolution `rec+0x5e`
est passé au getter mais **ignoré** (RET 8, second argument inutilisé) [O].

## 3. TS_SC_ENTER (3) d'une invocation — obj_type 4, 96 octets [O]

Aiguillage : `type` (+7) = **1** et `obj_type` (+0x19) = **4** → FUN_006a9430 (`network_protocol.md` §8.1).
Taille copiée par le parseur : 96 (pet obj_type 7 : 95). Layout confirmé par deux sources indépendantes :
les lectures de FUN_006a9430 et le **SMSG_ENTER synthétique** que FUN_006ae3a0 fabrique (0x6c o. = 0x60 + 0xc,
`obj_type` 4, nom `"summon"`) pour la prévisualisation locale.

| Offset | Type | Champ | Lecture / effet |
|---|---|---|---|
| +0x07 | u8 | type = 1 | |
| +0x08 | u32 | handle (= summon_handle) | clé objet ; `[mgr+0xf4]->vtbl+0x1a4(handle)` ≠ 0 → **créature du joueur local** |
| +0x0c / +0x10 / +0x14 | f32 | x, y, z | z recalculé sur le terrain |
| +0x18 | u8 | layer | obj+0x50 |
| +0x19 | u8 | obj_type = 4 | FUN_0095d510 |
| +0x1a..+0x3f | bloc commun (38 o.) | status, face (+0x1e → obj[7]), hp (+0x22 → vtbl+0x208), max_hp, mp, max_mp, level (+0x32), race, skin_color, is_first_enter, energy (+0x3c, > 0 → FUN_00959280) | FUN_009597e0 (`network_protocol.md` §8.2) |
| +0x40 | u32 | **master_handle** (maître) | autre créature : vtbl+0x22c(master) ; puis rattachement au maître (ci-dessous) |
| +0x44 | EncodedId (8 o.) | **code** = `db_creature.id` | décodé (lo = w3+2(w0+w2), hi = w1+2(w0−w2)) et cherché dans la base créature (FUN_006acb90) |
| +0x4c | char[19] | name | FUN_0095d4d0 (nom affiché) |
| +0x5f | u8 | ? | 3ᵉ argument du ctor SGameCreature (FUN_00963e10 → octet obj+0x1214) ; sens [?], **mettre 0** [D] |

Effets [O] :
- Créature **du joueur** (fiche connue) : objet `SGameLocalCreature` (0x1268 o., FUN_00969b90), niveau pris dans la
  fiche (`FUN_0095cfc0(fiche+0x20)`), IHM `refresh_durability`, message système 0x166 avec le nom.
  Sinon `SGameOtherCreature` (0x1224 o., FUN_00974ed0).
- Champs de la base appliqués : `rec+0x42` → vtbl+0x31c ; `rec+0x4e == 1` → FUN_0094ecd0 ; vitesses `rec+0x31` /
  `rec+0x35` (÷ 7) et échelle `rec+0x29` dans le ctor (FUN_00963e10).
- Maître : si `master_handle` ≠ 0 et l'objet maître existe (FUN_006b6440), le client appelle
  `maître->vtbl+0x220(summon_handle, 1)` ; si le maître est monté (état 0x11/0x12 ou mode 4) → FUN_006ab3f0. Sinon
  la paire `(master_handle, summon)` est mise en attente (vecteur monde+0xdc) jusqu'à l'ENTER du maître.
- Si le handle existe déjà, l'ENTER summon **met à jour** l'objet au lieu d'être ignoré (`network_protocol.md` §8.1).
- Le nom affiché vient du paquet (+0x4c) ; la base fournit modèle, icône, vitesses.

## 4. Lien carte ↔ créature [O sauf mention]

- La carte est un objet d'inventaire normal (TS_ITEM_INFO, 331 o.) dont l'ItemResource a `type` (+0xc) = **13**
  (testé `== 0xd` par l'icône FUN_0081f940 et l'info-bulle FUN_00783360).
- **`summon_code` (ITEM_INFO+0x13d, objet item+0x145) = `db_creature.id`** de la créature portée par la carte :
  l'icône de la carte l'encode et cherche la créature (FUN_006acb90) pour dessiner visage (`rec+0x186`), cadre de
  rang (`rec+0x20`, `game_panel_creaturecard_rank_0..5`, avec ITEM_INFO+0x20 enhance et +0x18), marque
  d'évolution (`rec+0x5e` → `game_mark_creature_evolution_01..03`).
- L'info-bulle suit la chaîne `rec+0x62` (forme suivante) pour lister les noms d'évolution (`rec+0x8`).
- `own_summon_handle` (ITEM_INFO+0x143) ≠ 0 indique un **objet porté par une créature** (équipement de créature),
  pas une carte (`network_protocol.md` §9.2) [O] ; l'équipement porté est signalé par 287 avec target_handle.
- La relation carte → créature côté réseau est **301** : `card_handle` = handle de l'item carte, `summon_handle`
  = handle réservé de la créature, `code` = même id que `summon_code` [D : cohérence attendue, non vérifiée par
  le client].
- **303 = formation** : 6 card_handle (pas des summon_handle) ; le slot 0 est la créature « principale » de
  l'IHM `formation_main`, 1..5 `formation_sub00..04` [D d'après les noms de contrôles].
- `rec+0x286` (card_id) = id d'ItemResource de la carte vierge associée à la créature (lookup FUN_00939600) [O
  lookup, D sens].

## 5. Invoquer / renvoyer : skills 4001 et 4002 [O sauf mention]

Aucun constructeur de TS_CS_SUMMON (304) n'existe : balayage des immédiats `0x130` (`mov r32`, `mov m16`,
`mov m32` avec id+checksum, `push`) sans résultat hors faux positifs (`cmp [reg+0x130]`). L'invocation est une
**compétence** :

| Skill | Nom (db_string) | delay_cast | Coût | Cible |
|---|---|---|---|---|
| 4001 | « Invocation de Créature » | 8,8 s − 0,8 s/niveau | MP 60 + 20/niveau | carte sélectionnée |
| 4002 | « Rappel de Créature » | 0,5 s | MP 5 | carte sélectionnée |

(valeurs lues dans `Resource\db_skill.rdb` avec `tools/rdb_dump.js` [O mesure]).

Chemin client :
1. La sélection d'une carte (fenêtre formation / invocation simple) émet SIMSG kind 0x41a → FUN_00711bc0 :
   `slot+8 = card_handle`, `slot+0xc = slot+0x10 = summon_handle` de la fiche.
2. FUN_0079c590 (action de compétence) : anti-répétition (≥ 20 unités d'horloge client depuis la dernière action) ;
   pour 4001 exige `FUN_00710a00() < 3` ; construit la requête `{skill_id, skill_level, target = slot+8 (card_handle),
   caster = handle du joueur}`.
3. FUN_006d1cc0 : skill inconnu → message 0x184 ; **4001/4002 avec target = 0 → message 0x17a** (aucune carte) ;
   puis FUN_006d8d40 : pour 4001/4002, `FUN_00968560(skill_id, level, target = card_handle, …)` (pas de choix de
   cible automatique) → file d'actions du joueur (vtbl+0x138).
4. Envoi **TS_CS_SKILL (400, 31 o.)** `skill_id = 4001|4002`, `target = card_handle` [D : dernier maillon
   FUN_0096b840 non retracé pour ces deux ids].

Réponse serveur attendue [D] : TS_SC_SKILL (401) incantation puis tir ; pour 4001, ENTER (obj_type 4, `handle` =
summon_handle de la fiche, `master_handle` = joueur) ; pour 4002, UNSUMMON (305) puis LEAVE (9) [D].

## 6. Monture [O sauf mention]

- Commandes de discussion `/mount_creature` et `/unmount_creature` (chaînes 0xd62c40 / 0xd62c50), envoyées en
  TS_CS_CHAT_REQUEST de type 0 sans argument (§17).
- 320 : si cavalier **et** créature existent → FUN_006ac060 (lien), et si `success` : les deux objets sont posés en
  `(x, y, z_terrain)` (FUN_00a69100, état 0x8c), animation vtbl+0x178, puis vtbl+0x284(msg) ; si l'un manque →
  FUN_006ab3f0(cavalier, créature, 1) (lien différé). Joueur local + success → message 0x168.
- 321 : lien défait (FUN_006ac060), animation vtbl+0x180 sauf mode particulier, vtbl+0x284 ; objets absents →
  FUN_006ab3f0(…, 0). Joueur local → message 0x169.

## 7. db_creature.rdb — 942 octets [O]

Chargeur **FUN_00660a40** : `FUN_005c01c0("db_creature.rdb")`, lecture de 0x84 (en-tête + count), puis par
enregistrement `read(rec, 0x3ae)` dans une structure de 0x3bc o. Fichier (archive data.003) :
**3 337 638 o., count 3 543 → (3 337 638 − 132) / 3 543 = 942 = 0x3ae** [O mesure].
Traitements au chargement [O] :
- filtre région : enregistrement **ignoré si `rec+0x3aa & code_pays ≠ 0`** (FUN_0098d5c0) ;
- `".jpg"` ajouté à la chaîne `rec+0x28a` ;
- clé = `rec+0x0` encodée (masques aléatoires en +0x3ae / +0x3b2, valeur en +0x3b0 / +0x3b4) ;
- après chargement, pour chaque `rec+0x62 > 0`, la cible reçoit `mem+0x3b8 = id` (forme précédente, en mémoire
  seulement).

| Off. | Type | Champ | Preuve / valeurs mesurées |
|---|---|---|---|
| 0x000 | i32 | **id** (= code de créature, clé) | [O] ; 60..10560, unique |
| 0x004 | i32 | model_id | [D] ; 333 valeurs |
| 0x008 | i32 | **name_id** | [O] texte affiché (info-bulle, évolutions) ; = id + 20000 pour 2 982/3 543 |
| 0x00c | i32 | ? | [?] 0..9 |
| 0x010 | i32 | type (clé de la table d'icônes FUN_0064ee80) | [O lecture, D sens] 0..20 |
| 0x014 | i32 | **species_id** | [O] même usage que `db_monster.species_id` (+0x34) dans la cible (FUN_0093abc0) ; 1..160 |
| 0x018 | i32 | ? | [?] 0..13 |
| 0x01c | i32 | ? | [O lecture FUN_006ad2d0, ? sens] 0..6 |
| 0x020 | u8 | **rank** (grade de carte) | [O] cadres `rank_0..5` ; 0..5 |
| 0x021 | i32 | stat_id | [D] = id pour 2 915/3 543 |
| 0x025 | f32 | size | [O lecture FUN_00964530, D sens] |
| 0x029 | f32 | **scale** | [O] FUN_00963e10 |
| 0x02d | f32 | target_fx_size | [O lecture FUN_0094e9d0, D sens] |
| 0x031 | i32 | **walk_speed** (÷ 7) | [O] FUN_00963e10 ; 40 le plus souvent |
| 0x035 | i32 | **run_speed** (÷ 7) | [O] FUN_00963e10 ; 80 le plus souvent |
| 0x039 / 0x03d | i32 | riding_walk_speed / riding_run_speed | [O] valeurs : 50 / 100 le plus souvent, ordre variable selon les montures ; jamais lues par le client (§17) |
| 0x041 | i8 | **is_riding_only** | [O] 0 : 3 507, 1 : 23, 2 : 13 ; monter exige ≥ 1 (FUN_006c6b20, §17) ; la fiche carte FUN_0075d920 n'affiche rien si < 0 ou == 1 |
| 0x042 | i32 | riding_motion_type ? | [O] → vtbl+0x31c à l'ENTER ; 0..6 |
| 0x046 | i32 | attack_range ? | [D] 20..2000 |
| 0x04a | i32 | walk_type ? | [O lecture FUN_00954810] |
| 0x04e | i32 | slant_type | [O] == 1 → FUN_0094ecd0 ; 0/1 |
| 0x052 | i32 | material | [O lecture FUN_00954730] |
| 0x056 | i32 | weapon_type | [O lecture FUN_009545b0] ; 101 / 106 / 111 |
| 0x05a | i32 | attack_motion_speed | [O] FUN_00953890 : 0 → −50 %, 1 → −40 %, 2 → −30 %, sinon inchangé |
| 0x05e | i32 | **form** (stade d'évolution 1..3) | [O] marques d'évolution ; id du stade 1 = id − form + 1 (FUN_0075d920) |
| 0x062 | i32 | **evolve_target** (id de la forme suivante, 0 = aucune) | [O] ; 2 310 > 0, toutes existantes |
| 0x066 / 0x06a / 0x06e | i32 | camera_x / y / z | [D] |
| 0x072 / 0x076 / 0x07a | f32 | target_x / y / z | [D] (−0,3 / −0,06 / 14,86 partout) |
| 0x07e | char[256] | **model** | [O] FUN_009539e0 |
| 0x17e | i32 | motion_file_id | [O lecture FUN_009530c0] |
| 0x182 | i32 | face_id | [D] toujours 0 |
| 0x186 | char[256] | **face_file_name** (icône) | [O] icônes de carte |
| 0x286 | i32 | **card_id** (ItemResource de la carte) | [O lookup FUN_00939600] ; 540200..540203 surtout |
| 0x28a | char[256] | **illust_file_name** (+ « .jpg ») | [O] FUN_0075b5a0 |
| 0x38a | i32 | text_feature_id ? | [D] 3002601… (ids de texte) |
| 0x38e | i32 | ? | [?] toujours 0 |
| 0x392..0x3a2 | i32 ×5 | ? (liste d'ids) | [?] 46..137 surtout, 0x3a2 toujours 0 |
| 0x3a6 | i32 | texture_group | [O lecture FUN_00965fc0] ; −1 le plus souvent |
| 0x3aa | u32 | **local_flag** (masque de région) | [O] filtre au chargement ; 0 partout |

Les noms marqués « ? » reprennent l'ordre usuel des colonnes `SummonResource` (serveurs epic) ; seuls les
champs [O] ont un usage client établi.

## 8. db_summonexp.rdb — 24 octets [O]

Quatre chargeurs identiques (FUN_00647c90, FUN_006482f0 singleton, FUN_00648510, FUN_006486b0) :
`read(rec, 0x18)` par enregistrement. Fichier (data.007) : **4 932 o., count 200 → 24** [O mesure].

| Off. | Type | Champ | Preuve |
|---|---|---|---|
| 0x00 | i64 | **exp cumulée** pour passer du niveau `i+1` au niveau `i+2` (enregistrement i) | [O] FUN_00648260(n) = rec[n−1].exp ; FUN_006481b0(exp) = premier i tel que rec[i] ≤ exp < rec[i+1], niveau = i + 2 |
| 0x08 | i64 | ? | [?] non lu par le client ; 0 à partir de l'enregistrement 80 |
| 0x10 | i64 | ? | [?] non lu par le client ; 0 à partir de l'enregistrement 100 |

Exemples : rec[0] = (5, 1068, 21798), rec[1] = (17, 2808, 49728), rec[199] = (57 566 988 928 792, 0, 0).
La ferme à créatures (FUN_0088ee30) plafonne le niveau affiché par stade : **60 / 115 / 150** pour form 1 / 2 / 3 [O].

Autres tables mesurées (non analysées côté client) [O mesure] : db_creatureenhance 6 × 12, db_creaturefarm
108 × 4, db_monster_creature 396 × 48, db_pet 160 × 344, db_summonrandomskill 152 × 68 (chargeur
`SSummonRandomSkillDB`).

## 9. Séquences [D sauf ids, tailles et formats marqués O]

- **Connexion avec cartes** : … TS_SC_INVENTORY (207) contenant les cartes (type 13, `summon_code` = id créature)
  → pour chaque carte liée : **301** `card_handle, summon_handle, name, code, level, sp` → STAT_INFO (1000),
  HPMP (509), LEVEL_UPDATE (1002), EXP_UPDATE (1003) avec `handle = summon_handle` → **303** formation (6
  card_handle, 0 = vide). Le client n'a besoin d'aucun ENTER tant que rien n'est invoqué.
- **Ouvrir la formation** : C→S 324 (+7 = 1 si la fenêtre n'est pas ouverte) → S→C 303 (open_dialog). Modifier :
  C→S 303 (6 card_handle) → S→C 303 confirmé.
- **Invoquer** : sélection de carte (local) → C→S TS_CS_SKILL 4001, target = card_handle → S→C TS_SC_SKILL
  (incantation 8,8 − 0,8·lv s, puis tir) → **ENTER obj_type 4** (`handle` = summon_handle, `master_handle` =
  joueur, `code` encodé, `name`) → STAT_INFO / HPMP pour summon_handle.
- **Renvoyer** : C→S TS_CS_SKILL 4002, target = card_handle → S→C SKILL → **305** summon_handle → LEAVE (9).
  Le serveur peut prévenir par 306 (summon_handle, délai) avant un renvoi forcé.
- **Monture** : C→S TS_CS_CHAT_REQUEST `/mount_creature` → S→C **320** (cavalier, créature, x, y, success = 1) ;
  `/unmount_creature` → **321** (§17).
- **Montée de niveau** : EXP_UPDATE (1003) puis LEVEL_UPDATE (1002) avec summon_handle ; barre d'EXP recalculée
  depuis db_summonexp (§8). **Évolution** (dialogue d'éleveur, créature dans sa carte) : S→C **307**
  (card_handle, summon_handle, nouveau name/code), puis 301 avec le nouveau code et la carte (§16).
- **Renommer** : objet « Change-Nom de Créature » → S→C 322 (summon_handle) → C→S 323 (`name[19]`) → S→C 301 avec le
  nouveau nom (§15).
- **Suppression d'une carte** : S→C 302 (card_handle) puis retrait d'inventaire.

## 10. Limites / inconnues

- **TS_CS_SUMMON (304)** : absent du client (recherche par motifs d'immédiats, non exhaustive pour une construction
  indirecte). Le dernier maillon « action → TS_CS_SKILL » pour 4001/4002 n'a pas été retracé jusqu'à FUN_0096b840.
- Écrivain de `slot+0x34` / `+0x38` (créatures invoquées, max 2) et usage du test `FUN_00710a00() < 3` : non trouvés.
- Consommateurs de 306 (kind 0x28), 322 (kind 0x67) et de l'octet `open_dialog` de 303 : non identifiés (IHM).
  Mise à jour de la fiche par 307 non localisée.
- Paquet 311 (hors table TM_) : seule l'écriture `[DAT_00ed0998]+0x11f4` est observée.
- ENTER +0x5f (octet du ctor SGameCreature) et `db_creature` +0x0c, +0x18, +0x1c : sens inconnu (+0x392..+0x3a2 = arbres de
  compétences, §18).
- db_summonexp colonnes +0x08 / +0x10 : jamais lues par le client.
- TS_SC_TAMING_INFO : modes 0 à 3 décrits dans `taming_protocol.md` §2 ; sens des modes 2 et 3 déduit.
- Tailles S→C = étendue lue par le parseur ; un serveur officiel peut envoyer des octets supplémentaires ignorés.
- Pets (350–354, ENTER obj_type 7 de 95 o.) : seulement effleurés (FUN_006aab90 lit master +0x40, code +0x44,
  name +0x4c, sans l'octet +0x5f).

## 11. Adresses

| Adresse | Rôle |
|---|---|
| 0xa2fed0 | parseur S→C (cases 0x12d–0x142) |
| 0x6d2e60 | gestionnaire jeu : kinds 0x23/0x24/0x25 (301/302/303), 0x3a (324), 0x419 (303 C→S), 0x41a, 0x46d (323), 0x4e1 (452), 0x21/0x22/0x37/0x48/0x12 (mises à jour de fiche), 0x4d/0x4e (messages monture) |
| 0x6b2130 | monde : kinds 0x27 (305), 0x29 (307), 0x2e (310), 0x4d → 0x6afa10, 0x4e → 0x6b0e70 |
| 0x6a9430 / 0x6aab90 | ENTER summon / pet |
| 0x6ae3a0 | ENTER synthétique (prévisualisation d'invocation) |
| 0x969b90 / 0x974ed0 / 0x963e10 | ctors SGameLocalCreature / SGameOtherCreature / SGameCreature |
| 0x70ffd0 / 0x7102f0 / 0x711b30 / 0x711bc0 | fiche : ajout (301) / retrait (302) / formation (303) / carte sélectionnée |
| 0x710be0 / 0x710ab0 / 0x710a00 / 0x710820 / 0x7108f0 | fiche connue / fiche en formation / nb invoquées / summon_handle du slot i / card_handle du slot i |
| 0x711250 / 0x710ef0 / 0x7111f0 / 0x710f50 / 0x711400 / 0x711120 | level / exp / jp / hp / sp / équipement de créature |
| 0x710d30 | barre d'EXP de créature (db_summonexp) |
| 0x79c590 / 0x6d1cc0 / 0x6d8d40 | action de skill (4001/4002 → carte sélectionnée) / contrôles / construction de l'action |
| 0x6c9420 / 0x6d09a0 / 0x6d0940 | envois 303 / 323 / 452 |
| 0x660a40 / 0x6608a0 / 0x6acb90 | chargeur db_creature / singleton / lookup par EncodedId |
| 0x647c90 / 0x6482f0 / 0x648510 / 0x6486b0 | chargeurs db_SummonExp |
| 0x648260 / 0x6481b0 | SummonExp : exp(n) / niveau depuis exp |
| 0x81f940 / 0x81d390 / 0x81d530 / 0x783360 | icône de carte / cadre de rang / marque d'évolution / info-bulle de carte |
| 0x88ee30 | ferme à créatures (plafonds 60/115/150) |
| 0x773cf0 | fenêtre « simple summon » (6 slots) |

## 12. Implémentation RappelzCore (2026-11-24) — socle

Choix du serveur, **[D]** sauf formats [O] ci-dessus :

| Élément | Choix |
|---|---|
| Données | `db_creature.rdb` → `Creature.dbc` (48 colonnes, 942 octets, schéma de `tools/rdb_dump.js`) ; `rz_rappelz::creatures::CreatureBook` |
| Contrôle du schéma | fin de lecture = fin du fichier ; 3 543 `name_id` sur 3 543 résolus dans `String.dbc` ; 3 485 `card_id` > 0, tous des objets existants ; 2 310 `evolve_target`, tous égaux à id + 1 et sur la même carte |
| Carte → créature | `Item.summon_id` des objets du groupe 13 (132 cartes sur 138 ; 6 vierges). `card_id` ne suffit pas : 53 cartes pour 3 485 créatures, dont 4 cartes génériques qui en couvrent 3 318 |
| Persistance | table AzerothCore `character_pet` inchangée : `id` = guid de l'objet carte, `entry` = id de créature, `slot` = place de formation (0..5) ou 100 ; ligne créée au niveau 1 à la première possession |
| Handles | 0x3000_0000 + guid de la carte |
| Connexion | inventaire (`summon_code` rempli), puis par carte 301, 1002, 1003, 509, puis 303 |
| Formation | 303 reçu : cartes du sac, connues et sans doublon ; confirmé par 303 (la formation en vigueur si la demande est refusée) ; 324 → 303 |
| Invoquer / renvoyer | compétences 4001 / 4002 **apprises**, carte dans le sac, PM (60 + 20/niveau, 5) ; une créature par joueur ; réponse TS_SC_RESULT(400) ; renvoi : 305 puis LEAVE |
| Suivi | rejoint le maître au-delà de 40, s'arrête à 20 ; téléportation, changement de couche ou écart > 300 : réapparition près du maître ; départ du maître : renvoi |
| Échange | la créature suit sa carte (nouveau propriétaire, hors formation) ; carte d'une créature invoquée : ni échange ni entrepôt |
| Pertes évitées | carte liée : ni vente ni dépôt au sol (l'objet y perdrait son guid) ; la destruction volontaire de la carte supprime la ligne |
| GM | `.learn <id> [niveau]`, comme AzerothCore |

Validation (MariaDB de test isolée, `rz-bot --summon` / `--unsummon`) : carte 540035 → fiche « Yéti » (1801),
formation enregistrée, ENTER de type 4, renvoi (305 puis LEAVE) ; dépôt au sol refusé ; échange de la carte entre
deux joueurs : 302 chez l'un, 301 chez l'autre, `character_pet.owner` modifié. **Non vérifié : client graphique
d'origine.**

Restent à faire : combat et EXP des créatures, statistiques réelles (PV/PM provisoires tirés du niveau, pleins à
chaque invocation), équipement de créature, familiers
(350–354), double invocation. L'apprivoisement (310) est fait : `taming_protocol.md`. Le renommage (322/323) est fait : §15. L'évolution (307) est faite : §16. La monture (320/321) est faite : §17. L'incantation et TS_SC_SKILL de 4001/4002 sont faits :
`skill_protocol.md` §14.

## 13. Créature pilotée par le client — combat (2026-11-26)

### 13.1 Constats (sous-agent ; envoi d'attaque relu en FUN_0096b6c0, `ev_c95175f56f039cf256ddda1cce5c6d35fab882d5f97e2a0f64508c919b9c85ec`)

- **La créature locale a sa propre IA côté client** (SGameLocalCreature, vtable 0xd61844 ; machine SLocalCreatureStateMachine,
  vtable 0xd60004 ; script `CreatureState_Script.lua` appelé toutes les 1 000 ms). Elle envoie elle-même, **avec son propre handle** :

| Paquet | Taille | Corps |
|---|---|---|
| TS_CS_ATTACK_REQUEST (100) | 15 | +7 handle de la créature [O relu] ; +0xb cible |
| TS_CS_MOVE_REQUEST | — | handle de la créature (constructeur 0x9efe50) ; suivi derrière le maître (0x96bbf0) |
| TS_CS_SKILL (400) | 31 | +9 caster = handle de la créature ; fiche db_skillstage exigée, sinon rien n'est envoyé |
| TS_CS_CANCEL_ACTION (150) | 11 | +7 handle de la créature ; envoyé aussi après TS_SC_CANT_ATTACK, sauf raisons 5 et 6 |
| TS_CS_UPDATE (503) | 19 | +7 handle de la créature, toutes les 4 000 ms |

- Ordres du joueur (FUN_006d0eb0) : 0x1d « attaque créature » (sélection, sinon cible automatique à 360), 0x1f « joueur et créatures »,
  0x1e « rappel ». Aucun ordre « rester » trouvé. Aucune riposte autonome : l'attaque reprend après un ordre ou un ATTACK_EVENT.
- Réception : ATTACK_EVENT et SKILL dont l'attaquant ou la cible est la créature sont traités comme pour un monstre ; handles inconnus →
  TS_CS_QUERY. Kinds de fiche (FUN_006d2e60) : 0x21 = 1002, 0x22 = 1003, 0x37 = 509, 0x48 = 514 (SP), 0x12 = 287, avec le handle de la
  créature, sans ENTER. 403 avec target = créature remplit sa liste de compétences.
- Mort : PV < 1 → animation ; **aucun renvoi automatique côté client** ; au bout de 5 s, boîte de résurrection seulement si un état de
  type 109 l'autorise.

### 13.2 Défauts corrigés

L'ATTACK_REQUEST et le CANCEL_ACTION d'une créature étaient appliqués **au joueur** (le champ handle était ignoré) ; les déplacements de
la créature étaient rejetés.

### 13.3 Implémentation RappelzCore

| Élément | Choix |
|---|---|
| Commandes | ATTACK_REQUEST, MOVE_REQUEST et CANCEL_ACTION avec le handle d'une créature : acceptés pour la créature **du joueur**, vivante ; départ d'un déplacement à 60 au plus de la position serveur |
| Conduite | le premier déplacement envoyé par le client désactive le suivi et la poursuite par le serveur (gardés pour un client sans IA de créature, comme `rz-bot`) |
| Coups | règle provisoire du joueur : attaque et défense selon le niveau, ± 10 %, un coup toutes les 1,5 s, états compris ; portée `attack_range` de db_creature × 12 / 100, bornée à 20..80 **[D]** |
| Riposte | le monstre frappé vise la créature ; ses coups lui retirent des PV (509 aussi envoyé au maître pour la fiche) |
| Mort | plus d'attaque ni de cible ; renvoi (305 puis LEAVE) au bout de 5 s **[D]** ; PV pleins à la prochaine invocation |
| Récompense | au maître **[D]** ; **la créature ne gagne pas encore d'EXP** |
| Compétences de créature | apprentissage : §18 ; lancement : §19. Le refus d'alors (TS_SC_RESULT 400 non nul) ne libérait pas la créature : le RESULT ne va qu'au personnage (§19.1) |

Validation (MariaDB de test isolée, `rz-bot --summon --summon-attack`) : Yéti niveau 1 invoqué, attaque avec son handle, deux coups de 5,
riposte du monstre (52 puis 49 : PV 100 → 48 → 0), renvoi 5 s plus tard ; le joueur ne part pas au combat. Tests unitaires : ordres
d'un autre joueur ou contre une cible invalide refusés, riposte, mort, renvoi, déplacement du client sans suivi imposé.
**Non vérifié : client graphique d'origine** (son IA de créature n'a jamais tourné contre ce serveur).

## 14. EXP et niveau des créatures (2026-11-26)

### 14.1 Constats (sous-agent, non relus)

- **TS_SC_EXP_UPDATE (1003)** avec le handle de la créature : EXP **totale cumulée** (i64) et JP. Barre (FUN_00710d30, fenêtre
  FUN_00764d10) : base = SummonExp(niveau − 1), plage = SummonExp(niveau) − base, progression = exp − base ; SummonExp(n) = ligne n − 1 de
  db_summonexp. **Le stade d'évolution est ignoré** ; les plafonds 60 / 115 / 150 n'existent que dans la ferme. Barre pleine au plafond :
  exp = SummonExp(niveau maximal).
- **Aucun message de gain pour une créature** : le texte de gain (0xc9, 0xcb…) est réservé au joueur local. Texte 240 « Bonus de
  Créature » : TS_SC_BONUS_EXP_JP (1004), entrée de type 3 ; textes 10405 et 76000541 : non référencés par l'exécutable.
- **Effet de bord probable [D]** : pour une créature invoquée, le gain calculé 2 s après un 1003 est transmis à la fenêtre de la créature,
  qui le prend pour ses PV (FUN_00764380 ne regarde pas le type) jusqu'au 509 suivant.
- **TS_SC_LEVEL_UPDATE (1002)** : niveau de la fiche et barre recalculés ; effet 8001 sur la créature invoquée, sans message ; **le
  niveau n'est jamais recalculé depuis l'EXP** ; ordre 1002 / 1003 indifférent.
- 301 pour une fiche déjà connue : met à jour niveau, nom et code, mais pas la barre, et **ajoute une entrée en double** à la liste du
  gestionnaire : ne pas le renvoyer pour une montée de niveau.

### 14.2 Implémentation RappelzCore

| Élément | Choix |
|---|---|
| Gain | la créature **invoquée et vivante** du tueur gagne l'EXP du monstre × `Rappelz.SummonExpRate` (1,0 par défaut) **[D]** : le client ne donne pas la règle de partage ; les créatures en formation ne gagnent rien |
| Niveau | déduit de l'EXP cumulée par db_summonexp, plafonné au niveau maximal du stade (60 / 115 / 150), jamais en baisse |
| Plafond | au niveau maximal, EXP arrêtée à SummonExp(niveau maximal) : barre pleine, plus aucun gain (texte 1141) |
| Ordre | sauvegarde de `character_pet` (level, exp) **avant** 1003, puis 1002 si le niveau change ; message serveur au maître (le client n'en affiche aucun) |
| Montée de niveau | créature invoquée : PV et PM pleins au nouveau maximum (règle provisoire par niveau) |
| Jauge de PV | 509 de la créature renvoyé 2,5 s après chaque 1003, contre l'effet de bord ci-dessus |

Validation (MariaDB de test isolée) : Yéti de niveau 30 (EXP 1 500 000 posée en base) invoqué, monstre tué par la créature : +73 EXP au
joueur et à la créature (1 500 073), niveau recalculé à 36 depuis cette EXP, sauvegardé dans `character_pet`. Tests unitaires : niveaux
depuis l'EXP cumulée, plafond, récompense qui désigne la créature.
**Non vérifié : client graphique d'origine** (barre, effet 8001, jauge de PV).

## 15. Renommage de la créature invoquée (2026-12-07)

### 15.1 Constats

- **Objet** : 920004 « Change-Nom de Créature » et 950079 (même objet, non échangeable). Type 3, groupe 99, sans recharge,
  info-bulle « Permet de changer le nom de la créature actuellement invoquée. ». Leur `opt_type_0` vaut **115**, et aucun autre
  objet n'a cette option [O, données].
- **322 = +7 u32 summon_handle**, 11 octets [O]. FUN_00a2b3b0 copie le handle dans SMSG_SUMMON_NAME_CHANGE (kind 0x67, +0x13).
- **Saisie** [O] : FUN_00760c80 (fenêtre de créature), kind 0x67.
  - Exige le personnage local (FUN_009ee690).
  - Cherche la fiche par **summon_handle** : FUN_007104d0 renvoie fiche+0x20, avec le nom en +0x2c et le code en +0x44.
  - Ouvre SIMSG_UI_REQ_INPUTTEXT : id 0xea, titre 6784 « Changement de nom de créature », texte 6434 (évolution et nom
    actuel), **18 caractères au plus** (0x12).
- **Envoi** [O] : au retour de la saisie (kind 0x42e), un nom de 1 à 18 caractères part en 323 (kind 0x46d, FUN_006d09a0). Sinon
  le client affiche le texte 128 « Ce nom est invalide. ».
- FUN_0077ec10 ouvre la même saisie (0xea) depuis un autre élément d'interface, sans 322. Son déclencheur n'a pas été suivi [?].
- **Mise à jour du nom** [O] :
  - 301 pour une fiche connue : FUN_0070ffd0 retrouve la fiche par summon_handle (FUN_00710910) et réécrit sur place le nom
    (+0x4c), le code, le niveau et le handle de carte.
  - Le gestionnaire (FUN_006d2e60, cas 0x23) ajoute en plus une entrée de 0x28 octets à sa liste par carte, **en double**.
  - 302 (cas 0x24) retire toutes les entrées de la carte, appelle un virtuel +0x78 avec le summon_handle, puis détruit la fiche
    (FUN_007102f0). Ce n'est donc pas une simple mise à jour.
  - À l'ENTER de la créature, FUN_006c67b0 parcourt cette liste : une entrée en double y est traitée deux fois [D].
- **Textes** : 117 « Ce nom de créature est trop court. », 128 « Ce nom est invalide. », 132 « La créature a été renommée et
  s'appelle désormais : … ». Aucun lecteur client de 117 ou 132 n'a été trouvé : ni TS_SC_RESULT (FUN_006cf6b0 ne traite pas 323),
  ni texte `@PARTY` (FUN_008d13a0).

### 15.2 Implémentation RappelzCore

| Étape | Choix |
|---|---|
| Utilisation de l'objet (253) | option 115 → `UseEffect::RenameSummon`. Il faut une créature invoquée ; sinon refus (253 ACCESS_DENIED et message). Le serveur mémorise (objet, carte) et envoie 322. **Rien n'est consommé** à ce stade |
| Nom (323) | ticket à usage unique. Contrôles : objet toujours dans le sac, même créature toujours invoquée, nom de 2 à 18 caractères alphanumériques et 18 octets encodés au plus (minimum 2 comme `MinPetName` d'AzerothCore) [D]. Refus : TS_SC_RESULT(323, INVALID_TEXT) et texte 117 ou 128 en message serveur ; l'objet est gardé |
| Succès | `character_pet.name` et `renamed = 1` (comme le renommage de familier d'AzerothCore), **puis** consommation de l'objet ; 301 avec le nouveau nom (pas 302 + 301) ; texte 132 en message serveur ; l'entité du monde prend le nouveau nom pour les prochains ENTER |

Validation (MariaDB de test isolée, `rz-bot --summon --summon-code 2901 --rename <nom>`) :
- objet utilisé sans créature invoquée : refus, objet gardé ;
- « A » : 322, puis refus « trop court » ; « Loup<3 » : refus « invalide » ; l'objet reste dans le sac à chaque refus ;
- « Médor » : objet détruit, 301 « Médor », `character_pet` = Médor avec `renamed` = 1, fiche correcte après reconnexion ;
- nouvelle invocation : ENTER « Médor », puis renommage en « Rex » avec un second objet.

**Non vérifié** :
- le client graphique d'origine : saisie, effet de l'entrée en double, nom au-dessus de la créature ;
- l'affichage chez les autres joueurs qui voient déjà la créature : ils n'ont le nouveau nom qu'au prochain ENTER [D].

| Contenu | Evidence ID |
|---|---|
| 322 : FUN_00a2b3b0 | `ev_5b63212b8d1782b00dd6b2eb62e556526b5af3f5bc6f6d8b09bb1c28f3a32ff9` |
| Fenêtre de créature FUN_00760c80 (kinds 0x67, 0x42e, 99) | `ev_780ba2c3d95d88a531839f0a38232ed76766a01c0b000b151d739383126eb76f` |
| Recherches de fiche FUN_007104d0 / FUN_00710910, personnage local FUN_009ee690 | `ev_cfe5d0eac527aea628667498b5759f07220bb02a4fe512829efb50ec247d78b5` |
| 301 sur une fiche connue FUN_0070ffd0 ; destruction FUN_007102f0 | `ev_004639579674478fa1c193b04cc34e4996b42d5fa9204f38ed6db194d50933bc` / `ev_a472e85f8375de7fd66744303a45804a3075da9cad85fd1932f99d576ca70188` |
| Gestionnaire FUN_006d2e60 (cas 0x23 / 0x24 / 0x46d) | `ev_451b36618809eaf0385248ac1b6051152070e7fc39a112567f11c8893bca18c5` |
| ENTER de la créature FUN_006c67b0 ; autre ouverture de la saisie FUN_0077ec10 | `ev_73273a4c38f5ca79d10bf0f9a8ce9c1ea4524b6cedc3e2f0c1be0a55a1b32d03` / `ev_2cc8f4481bb85b6345ad2fd09f6951a9881d99293789e4c5b2d248e70b7c2eb5` |

## 16. Évolution des créatures (2026-12-07)

### 16.1 Constats

- **Pas de paquet de demande.** Le client ne contient que la commande MJ `/run creature_evolution(%u)` (FUN_006de970,
  sans appelant direct, à côté des autres `/run set_creature_value(...)`). C'est une fonction du script serveur, appelée
  normalement depuis le dialogue d'un PNJ [O].
- **Éleveurs** : PNJ dont le `contact_script` est `NPC_CreatureSetup_*_contact()` [O, données] :

  | PNJ | Nom | Script |
  |---|---|---|
  | 1001 | Andariel | `NPC_CreatureSetup_Deva_contact()` |
  | 2001 | Schweinatz | `NPC_CreatureSetup_Asura_contact()` |
  | 3025 | Rudmiyu | `NPC_Tutorial_CreatureSetup_contact()` (tutoriel) |
  | 4001 | Aleia | `NPC_CreatureSetup_Gaia_contact()` |
  | 6001 | Mars | `NPC_CreatureSetup_Rondoh_contact()` |
  | 7001 | Neville | `NPC_CreatureSetup_Secroute_contact()` |
  | 7029 | Guesso | `NPC_CreatureSetup_Ancient_relic_contact()` |
  | 15075 | Aleia (MJ) | `NPC_CreatureSetup_Gaia_contact()` |

  L'import copie ce script dans `creature_template.ScriptName`.
- **Règles**, d'après les textes des éleveurs (90100112, 90400112, 90702912) :
  - stade 1 → 2 au **niveau 50**, stade 2 → 3 au **niveau 100** ;
  - une créature qu'on ne fait pas évoluer continue de monter (« surévolution »), avec plus de points de compétence ;
  - la créature doit être dans sa carte (90100115).
- **Données** : la forme suivante est `evolve_target` (§7), toujours id + 1, d'un stade de plus, sur la même carte. Exemple :
  2901 « Loup Bleu » → 2902 « Loup de Guerre » → 2903.
- **Textes du dialogue** : 90010064 « Évolution de Créature », 90100113 (choix), 90100114 (aucune créature prête), 90100115
  (créature invoquée), 90100116 (confirmation, `#@creature_name@#`), 90100117 (félicitations). Les autres villes ont des
  séries équivalentes (902…, 904…, 906…, 907…).
- **307 côté client** [O] : traité seulement par le gestionnaire monde (FUN_006b2130, kind 0x29).
  - Il appelle un virtuel +0x198, puis pose l'effet 0x13cb sur la créature si elle est présente (type 4).
  - Le gestionnaire jeu (FUN_006d2e60) ne le traite pas : la fiche (code, nom) n'est mise à jour que par un 301, qui
    réécrit la fiche existante (§15.1).
- Les commandes MJ `set_creature_value(…, "ev_1_level" / "ev_2_level", …)` indiquent que le serveur d'origine gardait le
  niveau de chaque évolution [O, chaîne]. Ce n'est pas repris : AzerothCore n'a pas de colonne pour ça.

### 16.2 Implémentation RappelzCore

| Étape | Choix |
|---|---|
| Éleveur | `creature_template.ScriptName` contient `CreatureSetup` ; son dialogue gagne l'entrée « Évolution de Créature » (trigger `creature_evolution_list()`) |
| Liste | cartes du sac dont la créature a une forme suivante et atteint le seuil (50 au stade 1, 100 au stade 2) ; trigger `creature_evolution(<handle de carte>)` ; aucune : 90100114 |
| Choix | créature invoquée **ou en cours d'invocation** : 90100115 ; sinon confirmation 90100116, trigger `creature_evolution_confirm(<handle>)` |
| Évolution | contrôles refaits. `character_pet.entry` passe à la forme suivante ; niveau et EXP sont gardés [D]. Un nom jamais changé (égal au nom de la forme) prend celui de la nouvelle forme ; un nom choisi est gardé [D]. Puis 307, 301 (nouveau code) et la carte (`summon_code`), et le texte 90100117 |
| Contrôle | l'éleveur doit rester visible à chaque étape (comme l'entrepôt) |

Validation (MariaDB de test isolée, `rz-bot --talk --evolve` près d'Andariel) :
- Loup Bleu niveau 1 : « aucune créature prête » ;
- niveau 50 : liste, confirmation, 307 puis 301 « Loup de Guerre » (2902) et carte 2902, base à jour ;
- reconnexion : fiche et carte 2902, invocation de la nouvelle forme ;
- forme 2 au niveau 50 : plus rien à faire évoluer ;
- niveau 100 pendant l'invocation : refus 90100115 ;
- créature rangée dans sa carte : 2903, le nom « Médor » est gardé.

**Non vérifié** : le client graphique d'origine (effet, fiche, icône de la carte).

| Contenu | Evidence ID |
|---|---|
| `/run creature_evolution(%u)` : chaîne, xref et FUN_006de970 | `ev_c50217bed422e42245cdbb99f9d7255de3ffd70388d137ca31b7866ace87a4cd` / `ev_71007b32482a8530ec6ac6890288217490474018f7c48a2738dfa9813f017fdb` |
| Commandes `/run` du client (dont `set_creature_value`, `ev_1_level`) | `ev_0389ed27f617f00ce4aded52770fdd47bbe9cbd2a01a9a8a28bc86f5a99cc163` |

## 17. Monture sur créature (2026-12-07)

### 17.1 Constats

- **Demande** [O] : FUN_0096f6f0 et FUN_0096f9b0 sont les entrées 0x2ac et 0x2b8 de la vtable 0xd628d8, dont le
  RTTI (0xe10520 → 0xeb2698) est `SGameLocalPlayer`. Après l'anti-répétition FUN_0096ff70 (sinon texte 0xdd),
  elles appellent `vtbl+0x10c(0, nom, "/mount_creature")` (ou `"/unmount_creature"`). `vtbl+0x10c` (FUN_009f2e80)
  remonte à l'objet parent (`+0x5c`, entrée 0x110). La signature est celle de l'envoi de chat FUN_006d77a0(type,
  cible, texte) [D, chaîne non suivie jusqu'au bout]. Le serveur reçoit donc un TS_CS_CHAT_REQUEST de type 0 dont
  le texte est `/mount_creature`, **sans handle de créature**.
- **Contrôles du client avant de monter** [O] (FUN_006c6b20). Chacun a son texte :
  - créature invoquée : 0x17a ;
  - `is_riding_only` (rec+0x041) ≥ 1, sinon 0x177 « You may not ride that creature. » ;
  - joueur immobile : 0x16d ;
  - créature utilisable (octet +0x630) : 0x177 ;
  - distance joueur ↔ créature ≤ 36 : 0x178 « not close enough » ;
  - pas de monture en donjon : 0x1b4.
- **Textes** [O] : 0x168 et 0x169 viennent du client (« You mount / dismount your #@creature_name@# ») ;
  0x16a « fallen off your mount » ; 0x16f « Action impossible en chevauchant une monture ».
- **`is_riding_only`** [O, valeurs ; D, sens] :

  | Valeur | Nombre | Exemples |
  |---|---|---|
  | 0 | 3 507 | créatures ordinaires (Loup, Yéti…) |
  | 1 | 23 | montures seules : Ornitho, Lydian, Tigre Blanc, Oryx Sacré |
  | 2 | 13 | montures qui combattent aussi : dragons anciens, licornes, Lydian Roi et Empereur |

- **Vitesses de monture** rec+0x039 / +0x03d [O, valeurs ; D, sens] :
  - aucun des 66 lecteurs de la fiche (appelants de FUN_006acb90) ne les lit, donc la vitesse vient du serveur ;
  - l'ordre des deux colonnes varie : Ornitho 80 / 200, Lydian 80 / 230, dragon 280 / 100, licorne 260 / 120 ;
  - créatures ordinaires : 50 / 100.
- Table des commandes du client vers 0xd31200 (`sit`, `stand`, `ride`, `leave`, `mount_creature`…) : aucune
  référence directe ; non exploitée.

### 17.2 Implémentation RappelzCore

| Étape | Choix |
|---|---|
| Demande | `/mount_creature` et `/unmount_creature` sont interceptés dans le chat avant les autres commandes (`mount.rs`). Un argument éventuel est ignoré |
| Monter | première créature invoquée vivante avec `is_riding_only` ≥ 1, sinon 0x177. Distance ≤ 36 + 24 de marge [D], sinon 0x178. Le joueur s'arrête ; la créature est posée sous lui et cesse de combattre |
| Paquet | 320 (cavalier, créature, x, y, success 1) au cavalier et à ceux qui voient l'un des deux ; STAT_INFO avec la nouvelle vitesse |
| Vitesse | la plus grande des deux colonnes, jamais sous la vitesse à pied, plafonnée à 255 (MOVE en u8) [D]. Ornitho : 200 |
| Pendant la monte | la créature copie le mouvement du cavalier, sans MOVE à elle (le client les lie). Refusés au cavalier : son attaque et ses compétences sauf 4001 / 4002 (texte 0x16f, comme le client). Refusés à la créature : attaque et déplacement |
| Nouvel observateur | après les ENTER des deux objets, 320 avec `success` 0 : le client lie sans reposer ni afficher 0x168 [O, FUN_006afa10] |
| Descendre | `/unmount_creature` → 321 (flag 0) et vitesse rendue. Descente automatique : renvoi (321 avant 305), mort de la créature (321 + texte 0x16a), mort du joueur, déconnexion |
| Non fait | pas de contrôle « donjon » (0x1b4, aucune marque de donjon côté serveur) ; la monte n'est pas enregistrée en base (on repart à pied) |

Validation (MariaDB de test isolée, `rz-bot --summon --summon-code 1001 --mount`, carte de test passée en
Ornitho 1001 puis remise en Yéti) :
- montée : 320 `success` 1 chez Rcore et chez l'observateur Rtwo ;
- vitesse : STAT_INFO à 200, MOVE du joueur à 200 ;
- descente (`--late-cmd /unmount_creature`) : 321 et vitesse revenue à 120 ;
- Rtwo connecté pendant la monte : ENTER puis 320 `success` 0 ;
- Fenrir (2903, `is_riding_only` 0) : refus « Vous ne pouvez pas monter cette créature. » ;
- monté puis 4002 : 321 puis 305 ;
- déconnexion en étant monté : pas d'erreur serveur.

Test unitaire `mount_links_rider_and_creature_until_dismount` : il couvre aussi la mort de la monture et le refus
d'attaque de la créature.

**Non vérifié** :
- le client graphique d'origine (animation, liaison, vitesse affichée) ;
- en réel, le refus d'attaque ou de compétence du cavalier (code seulement) ;
- la vraie vitesse des montures officielles.

| Contenu | Evidence ID |
|---|---|
| xrefs de `/mount_creature` / `/unmount_creature` | `ev_0a8c88727aa4ad3b7306c5b9f5a71eed272e56e4349701dc9f6ff64e1ad81977` / `ev_0a17440a4cc7aec4be3e42861c7ca188966fb177682007127a3eb781d2a7f45f` |
| FUN_0096f6f0 / FUN_0096f9b0 (envoi des commandes) | `ev_6510448a36c4303d9febf77361ffa1ac7a188250200222123de074d1da8f10e0` |
| Entrée de vtable 0xd62b84, vtable et RTTI `SGameLocalPlayer` | `ev_7362ef0575af2d88856677e8d2590af6e01ce44ece2cde610a3fbfdf698764a5` / `ev_a85b1f812f6e021ffadd071a2f60a68d919f9915eb7d547c51018a0c33f27464` / `ev_1b3b31313117ec31d12369fc2feab6a64e0f471062a4470c8d95bffdb4bb9c0f` / `ev_4e6578fd328fdd2dfb87b5c42e6ffaa4e75d4d5a9ecc7ad8f66f743f3c9b732b` |
| FUN_009f2e80 (`vtbl+0x10c`), FUN_0096ff70 (anti-répétition) | `ev_dd7f80236a45196c2aa9fdf872243f967b5bfd0582224d3307cfba35d8b81fba` / `ev_7220e0100c976c73a45476c6144a4b7d496f5281db8fae9a45a96b09bf269574` |
| Envoi de chat FUN_006d77a0 | `ev_946a3be421ff43c3227f5f021cba67d8e5338c8fb8c860d945683597954194dc` |
| Chaînes « mount », table de commandes 0xd31200 | `ev_1f65fc47f579efb0b5a4b073554b14487931cf92c1def6617792f2232bb15709` / `ev_f4c449b3f4c588509e1e04b974a413d2e573e16b0011f871b0dc7ac75465065a` |
| Lecteurs de la fiche (dont FUN_006c6b20, contrôles de montée) | `ev_54a38c2b80fd6dd8fc884b8c04be709dfe251c8fe9d0675d7bca35eeac1d892c` / `ev_3abf5d256ebfe6b315626337a198390b4f9d79992070f4b59f3afc6691e20987` |

## 18. Compétences des créatures (2026-12-08)

### 18.1 Constats

- **Dos de la carte** [O] :
  - le bouton `button_flip` de la fenêtre carte 0x73 (FUN_0075cdd0) ferme 0x73 et ouvre 0x74 ;
  - si `wnd+0x46c` ≠ 0, il poste SIMSG 0x4e1 → FUN_006d0940 : **452** avec le `card_handle` (`wnd+0x468`) ;
  - la fenêtre 0x74 est SUICreatureCardBackWnd (`window_creature_card_back.nui`, vtable 0xd376e0, gestionnaire
    FUN_0075c790). Elle se remplit sur le kind 0xb2 : `+7 u16 n`, puis n × `{i32 skill_id, u8 level}`, soit
    9 + 5n octets, sans handle ;
  - un 403 dont la cible est le `card_handle` est ignoré : la réponse attendue est un 451 [D].
- **Niveaux de stade** [O] :
  - la fiche SCreatureSlotMgr garde trois int à fiche+0x88 / +0x8c / +0x90. FUN_0070ffd0 les met à 0 à la
    création de la fiche (301) ;
  - **seul FUN_00710e80 les écrit**, appelé par FUN_006cd320 pour chaque objet d'un TS_SC_INVENTORY (207). Il
    retrouve la fiche par le **handle de la carte** et recopie les int 1 à 3 du bloc `socket[4]` (entrée+0x28).
    Dans le paquet, pour l'objet i (base = 9 + i × 0x14b) : stade 1 à base+0x2c, stade 2 à +0x30, stade 3 à +0x34 ;
  - sans fiche (aucun 301 reçu avant), rien n'est écrit. Un 207 de la carte doit donc suivre le 301 ;
  - `socket[0]` d'une carte sert de clé aux raccourcis de compétence de créature : seul FUN_006e5640 le lit, pour
    retrouver la carte (`settings_protocol.md` §3) [O]. RappelzCore y met le guid de la carte.
- **Fenêtre d'apprentissage** SUICreatureSkillFundWnd (vtable 0xd39d6c) [O] :
  - fonctions : événements 0x769c30, SIMSG 0x769ac0, liste 0x76a100, ligne 0x76a900, apprentissage 0x76b0f0 ;
  - **onglets** (FUN_0076a100) : un par niveau de stade consécutif non nul et différent de −1 ;
  - **arbres** : chaque forme de la chaîne d'évolution (forme précédente via FUN_00660920) lit 5 `skill_tree_id`
    à db_creature rec+0x392..+0x3a2. Pour 133 créatures, rec+0x392 = id de la créature (1801 → arbre 1801) ;
  - **filtres de ligne** :
    - `job_lv` (row+0x18) ≤ niveau du stade de l'onglet ;
    - `cenhance_min` ≤ E ≤ `cenhance_max`, où E est l'octet +0x28 de l'objet carte [D : son enchantement] ;
    - `lv` (row+0x14) et `jp_ratio` (row+0x1c) ne sont jamais lus ;
  - **ligne** (FUN_0076a900) :
    - prérequis : niveau courant ≥ `min_skill_lv` − 1, et chaque `need_skill_k` au niveau `need_lv_k` ;
    - coût : db_skill `jp_L` (+0x15d + 4L) si L < 50, sinon `jp_50` ;
    - bouton « Up » grisé si les JP de la fiche (+0x40, i64) sont inférieurs au coût ;
  - **envoi** (FUN_0076b0f0) : exige cur + 1 ≤ `max_skill_lv` (row+0x10), puis envoie le **402** avec `target` =
    `summon_handle`, `skill_level` = cur + 1 ;
  - rafraîchissement de la fenêtre (FUN_00769ac0) : 403, 404, 1002, 1003 (JP de la fiche, FUN_007111f0), 507 avec
    les ids de propriété 8 / 9 / 0x12, TS_SC_RESULT de la requête 0x19a.
- **Données** [O] :
  - arbre 1801 au `job_lv` 1 : 44001 (max 1), 40002 et 40042 (max 10) ;
  - ensuite : 45105 (10), 45002 (15), 40522 / 40542 / 45205 (20), … jusqu'au `job_lv` 51 ;
  - toutes les lignes de créature ont `jp_ratio` 1 et `cenhance_max` 5 ;
  - 40002, 40042 et 44001 coûtent 1 JP par niveau sur les trois premiers niveaux.
- **Lancement par la créature** [O] : FUN_0096b840 (SGameLocalCreature) envoie un 400 de 31 octets avec
  `caster` = handle de la créature. Aucun contrôle de PM, de recharge ou de portée n'y figure ; ceux de
  l'appelant sont au §19.

### 18.2 Implémentation RappelzCore

| Élément | Choix |
|---|---|
| Stockage | `character_pet.abdata` (texte libre d'AzerothCore) : paires `clé=valeur;`, soit `jp`, `ev_1_level` et `ev_2_level`. `pet_spell` : une ligne par compétence, `guid` = carte, `spell` = id db_skill, `active` = niveau. Aucune colonne ajoutée |
| JP | gagnés avec l'EXP par la créature invoquée : JP du monstre × `Rappelz.SummonExpRate` **[D]**, même au niveau maximal. Sauvegardés avec l'EXP, puis 1003 sur la créature |
| Niveaux de stade | stade courant = niveau actuel. Stade quitté = niveau enregistré à l'évolution (`ev_i_level`), sinon seuil d'évolution de la forme (50 / 100) **[D]**. Jamais au-dessus du niveau actuel. Envoyés dans `socket[1..3]` de la carte (207) ; la carte est renvoyée après chaque 301 de connexion et à chaque niveau gagné |
| Règles | `SkillBook::creature_offer` : arbres de toutes les formes de la chaîne, chacun avec le niveau de son stade. Contrôles : `job_lv`, prérequis, JP et niveau maximal ; enchantement de carte compté 0 (pas encore enregistré) ; `lv` ignoré, comme le client |
| 402 | cible = une créature du joueur. Le niveau demandé doit être le suivant, sinon refus « périmée ». La base est écrite d'abord, en une transaction (abdata + pet_spell). Puis 1003 (JP restants), 403 de la compétence (type 0) et TS_SC_RESULT 0. Refus : TS_SC_RESULT non nul et message |
| Connexion | après le 301 de chaque carte : 1003 avec les JP, puis 403 complet (type 1) sur la créature |
| 452 | 451 avec les compétences de la carte, vide si la carte n'a pas de créature |
| Suppression | la carte détruite emporte ses lignes `pet_spell` |
| Non fait | compétences de base données sans apprentissage [D, non retenu] ; enchantement de carte. Lancement par la créature : §19 |

Validation (MariaDB de test isolée, `rz-bot --summon-code 1801 --creature-learn … --card-skills`, Yéti niveau 1
avec 3 JP posés en base) :
- 40002 niveau 1, 40002 niveau 2 et 44001 appris : 1003 à 2, 1 puis 0 JP, 403 de type 0, résultat 0 ;
- 45105 refusé (« Niveau de la créature insuffisant », code 6), puis 40042 refusé (« pas assez de JP ») ;
- en base : `abdata` = `jp=0`, `pet_spell` 40002 / 2 et 44001 / 1 ;
- reconnexion : 403 complet `[(40002, 2), (44001, 1)]`, 1003 à 0 JP, 451 identique. Niveaux de stade
  `[1, 0, 0]` pour le Yéti et `[50, 100, 100]` pour la carte Fenrir 2903 niveau 100 ;
- combat (Loup 719 posé par `.spawn`, Yéti invoqué) : +5 EXP et +3 JP pour la créature, niveau 2, carte
  renvoyée avec `[2, 0, 0]`, `abdata` = `jp=3`.

Données remises à leur état d'origine après le test.

Tests unitaires :
- règles de créature (`creature_rules_use_stage_level_card_enhancement_and_every_form_tree`, et sur les vraies
  données `available_local_creature_trees_follow_the_form_id`) ;
- niveaux de stade (`stage_levels_use_recorded_evolution_levels_then_thresholds`) ;
- `abdata` (`abdata_pairs_round_trip_and_bad_values_fall_back`) ;
- format du 451.

**Non vérifié** :
- le client graphique d'origine (onglets, fenêtre, dos de la carte) ;
- le partage réel des JP entre maître et créature sur un serveur officiel.

| Contenu | Evidence ID |
|---|---|
| FUN_0075cdd0 (`button_flip`, 452) / appelants de FUN_006d0940 | `ev_f5294be357a0f3dcd7a4a8cf557f6ad67d288d8e677ba1b2310623388363e1be` / `ev_9e5f5b102e90bf377ca6f37537ebd6734c1a9dbd67abc47858cae042b96013ef` |
| FUN_0075c790 (dos de la carte, kind 0xb2) | `ev_47fb27193e5d40f191681160955dcb2378ae7640f86d6540c90467905b6cb9be` |
| FUN_0076a100 (onglets, arbres, filtres) | `ev_3f043c0a43e56b1929bbbd68d59d9778c574ec8a4a46eb5464a2a32622dcb873` |
| FUN_0076a900 (ligne, coût, prérequis) et ses appelants | `ev_fd64ce961e9fd6de525b14e5612df1b5ec11be087b3e7fc0cb26ed31bc061233` / `ev_811da56370f082b7b8be15ea1a03bd54d4c9662fd8fb719c2c28ecd8bf4923a2` |
| FUN_0076b0f0 (envoi du 402) | `ev_b7a97df0720f90b93cd630ee9138c5f243bbf455c17aa545af8faeff2ab3847d` |
| FUN_00710e80 (niveaux de stade) : assembleur / appelants | `ev_af6fe3cf518f4e5cd175e0a44fd26c0946f8f1bf1ac80515b9b310fcee7bbed5` / `ev_32b969c4dcc685738849ef5902f9277ea89c0fdd773c0c1f84259bf4cde9e88a` |
| FUN_007104d0 (fiche par carte) : pseudo-code / appelants | `ev_7407e3a62f4f993437128896263781ad8a7fd15fa42e62f43aa9184b4acb52cd` / `ev_d845289f24db058c64f4982a69e7557f8fad37701ba09f999dc124b6d6b016d1` |
| FUN_006d2e60 (kind 0x16 → FUN_006cd320) : pseudo-code / appelés | `ev_fcbea5235e2a5efd24c35551e8aef307f4d76cbd22393a2b6ddcc8f4c383e1b3` / `ev_ef976b983b253f2390a926288a1a3b2007af021aecdcc393f74210da7ec7b519` |

## 19. Lancement des compétences par la créature (2026-12-08)

### 19.1 Constats

- **Envoi** [O] :
  - chaîne SIMSG 0x413 → FUN_006d1cc0 → FUN_006d8d40 → SInputSkill → FUN_00948460 → FUN_0098c130 (approche
    jusqu'à portée) → FUN_00949030 → FUN_0096b840, qui envoie le 400 de 31 octets avec `caster` = handle de la
    créature et le niveau en +0x1e ;
  - sources du SIMSG 0x413 : l'IHM (FUN_0079c590 avec `isPlayer` = 0, handle de la créature et compétence connue
    exigés, anti-répétition ; appelant 0x7700fa dans SUICreatureSkillWnd [D]) et la commande 5 de SGameWorld
    (vfunc 0x288, FUN_00a49e30 → FUN_006c7250 ; émetteur non identifié [?]). Aucune IA de lancement automatique
    observée.
- **Contrôles du client** (FUN_006d1cc0, chemin créature) [O] :
  - fiche de compétence présente (sinon texte 0x184) ;
  - pas de verrou de recharge (slot+0x2c, sinon 0x14f) ;
  - état de la créature (sinon 0x16f) ;
  - cible trouvée (sinon 0x13e) ;
  - **aucun contrôle de PM** : le coût n'est qu'affiché (FUN_0076d060) ;
  - portée : db_skill +0x16 × 12, ou portée d'attaque si −1 ;
  - cible (FUN_006c6f40) : la créature elle-même si db_skill +0xd ≠ 1, sinon la cible du joueur.
- **401 reçu** [O] :
  - routé par `caster` vers l'objet créature : FUN_006b06d0 → SGameLocalCreature vfunc 0x284 (FUN_00965e70) → machine
    d'état FUN_009486c0, aux mêmes branches que celle du joueur (FUN_009457f0) ;
  - CAST sans erreur → état 5 ; CAST en erreur 2 (TOO_FAR) avec la même compétence, le même niveau et la même cible →
    nouvelle approche puis nouvel essai ; autre erreur → état 8 ; FIRE → état 7 (minuterie de 1 500 ms) ; CANCEL →
    0xd ; COMPLETE → 8 ;
  - libèrent la créature : FIRE, COMPLETE, CANCEL et CAST en erreur ;
  - `caster_hp` / `caster_mp` sont appliqués à l'objet `caster` (FUN_006da6a0 en tête de FUN_006d2e60, puis
    FUN_0094f830) sur CAST sans erreur, FIRE et REGION_FIRE. Il faut donc envoyer ceux de la créature ;
  - FUN_00a2a7f0 lit `hp_cost`, `mp_cost`, `caster_hp` et `caster_mp` en i32 (paquet+0x20..+0x2c), la charge utile
    commence en +0x30 : conforme à `rz-proto`.
- **TS_SC_RESULT** [O] :
  - FUN_006b0020 ne le remet qu'à l'objet objMgr+0xbc, c'est-à-dire **le personnage** (écrit au login, FUN_006af6d0) ;
  - résultat 0 : ignoré, sauf FUN_0070d830 qui remet SSkillSlotMgr+0x24 du joueur à −1 ;
  - résultat non nul : c'est la machine d'état **du joueur** qui passe à l'état 8, avec un texte pour quelques codes ;
  - la créature n'est donc jamais libérée par un RESULT : **le refus du §13.3 (RESULT 400 non nul) était faux**.
- **Erreurs affichées** [O] : FUN_009d3db0 → FUN_009e30f0(code), même table que pour le joueur
  (`skill_protocol.md` §2.2). Pour une créature, le texte peut s'afficher deux fois (fenêtre 0x33) [D].
- **Recharges** [O] :
  - SCreatureSkillSlotMgr (gameMgr+0x6c, vtable 0xd33e7c), un slot de 0x38 octets par (compétence, handle) :
    - +0xa total ; +0xe reste ; +0x1c début d'horloge ;
    - +0x20 incantation ; +0x21 horloge armée ;
    - +0x2c verrou ; +0x30 durée du verrou (ms) ; +0x34 début du verrou ;
  - tick FUN_0070d4e0 ; total et reste sont multipliés par 10, donc en centièmes de seconde ;
  - 403 sur la créature (FUN_006d27c0) :
    - type 0 : FUN_0070c850 par compétence ;
    - type 1 : suppression des slots du handle, réajout, puis SIMSG 0x426 (fenêtre 0x34) ;
  - slot existant : total et reste copiés, +0x20 = +0x21 = 0 (**horloge effacée**), verrou intact. Slot nouveau avec
    un reste non nul : verrou, début = maintenant + (reste − total) × 10, horloge armée ;
  - FIRE (FUN_006cff80, 0x6d00bc) : FUN_0070d840 arme l'horloge (+0x21 = 1) et fixe son début et celui du verrou :
    maintenant si le reste stocké est nul, sinon maintenant + (reste − total) × 10. FUN_0070c5b0 pose ensuite le
    verrou pour total × 10 ms ;
  - fin : verrou levé à l'échéance. À l'expiration d'une horloge armée, reste = 0 et SIMSG_UI_SKILL_TIME_UPDATE
    (0x43a) ;
  - horloges `creature02_clockbox%02d` / `creature02_quick_clockbox%02d` dessinées seulement si +0x21 = 1
    (FUN_0076d060, FUN_007707f0) ;
  - [D] conséquence : un 403 reçu après le FIRE efface l'horloge, verrou intact, et la fin de recharge n'est plus
    annoncée. Reçu avant le FIRE avec reste = total, il ne change rien au départ de l'horloge ;
  - relu dans le binaire : FUN_006b0020 (RESULT remis au seul objet objMgr+0xbc), FUN_0070c850 et FUN_0070d840. Le
    rapport du sous-agent prévoyait une horloge « déjà écoulée » pour un reste nul au FIRE : c'est faux, elle part
    du FIRE.
- **Divers** :
  - 404 = « OnAddedSkillList » (ajouts de compétences), pas une recharge [O] ;
  - passifs de créature : non analysés [?]. FUN_0076fd00 ne sépare actives et passives que pour l'affichage [D].

### 19.2 Implémentation RappelzCore

| Élément | Choix |
|---|---|
| Demande | TS_CS_SKILL dont `caster` est le handle d'une créature du joueur (`creature_skills.rs`). Refus si la créature n'est pas à lui, n'est pas invoquée, est morte ou montée, si la compétence n'est pas apprise au niveau demandé (`pet_spell`) ou si son genre n'est pas encore pris en charge. Le refus « monté » du cavalier ne s'applique qu'à ses propres demandes |
| Genres ouverts | dégâts physiques et magiques (cible unique, zone, coups multiples) et malédictions, tous sur des monstres : 112 des 477 compétences actives des arbres de créature. Soins, bénédictions et bascules (cibles joueur ou créature) restent refusés, comme les 355 compétences sans fiche prise en charge. Soins et bénédictions : ouverts depuis au §21 |
| Déroulement | celui du joueur (`spells.rs`) : CASTING si la compétence a une incantation, FIRE, ou CANCEL. `caster` = créature, `caster_hp` / `caster_mp` = ceux de la créature. La créature ne suit plus son maître pendant l'incantation ; un déplacement, une attaque ou une cible perdue annule sans coût ni recharge |
| Portée | `cast_range` × 12, ou portée d'attaque de la créature (db_creature `attack_range`) si −1, plus la marge de 45 habituelle |
| Coût, puissance | PM **de la créature**, débités au FIRE. Puissance : règle provisoire selon le niveau, comme ses coups (attaque 12 + 4 × niveau, magie 10 + 2 × niveau), états compris **[D]** |
| Recharge | propre à la créature (clé : handle de la créature et groupe de recharge). 403 type 0 au maître **avant** le FIRE, `target` = créature, reste = total. Le 403 de connexion (type 1) et celui de l'apprentissage portent aussi les recharges en cours |
| Réponse | **aucun TS_SC_RESULT** pour une demande de créature. Refus : CASTING en erreur avec la créature pour lanceur, au maître seul. Codes 22 (recharge, texte 335) et 21 (PM, texte 305), affichés par le client ; sinon code 6, sans texte ni relance (≠ 2), et message du serveur |
| Récompense | monstre tué par la compétence : au maître, comme les coups de la créature (EXP et JP partagés, créature invoquée comprise) **[D]** |
| Régénération | créature invoquée hors combat : 5 % des PV et PM toutes les 3 s, 5 s après son dernier coup donné ou reçu ou sa dernière compétence, comme le joueur **[D]** |
| Non fait | passifs de créature (aucun effet), soins et bénédictions de créature (faits depuis, §21), IA de lancement côté serveur pour un client sans IA, code 2 (TOO_FAR) pour faire rapprocher la créature |

Validation (MariaDB de test isolée, `rz-bot --summon --summon-code 1801 --creature-cast …`, Yéti passé au niveau 10 avec
45105 et 40002 au niveau 1 dans `pet_spell`, Loup 719 posé par `.spawn` après l'invocation) :
- 45105 : CASTING de 100 cs (`caster` = Yéti, PV 280, PM 140) ;
- 403 type 0 avant le FIRE : 45105, total 1 500, reste 1 500 ;
- FIRE : deux coups de 71 et 73 dégâts, loup tué, PM de la créature à 86 (coût 54), ceux du joueur inchangés ;
- récompense : « Loup de Ullr vaincu : +5 EXP, +3 JP » au joueur et « Yéti : +5 EXP, +3 JP » ;
- relance juste après le FIRE : CASTING en erreur 22 avec le Yéti pour lanceur, aucun RESULT ;
- 40002 (passive) : erreur 6 et « Compétence de créature pas encore prise en charge. » ;
- 45205 (non apprise) : erreur 6 et « Compétence non apprise par la créature. ».

Données remises à leur état d'origine après le test.

Test unitaire `creature_casts_with_its_own_mp_cooldown_and_rewards_its_master`. Il vérifie :
- les PM et la recharge propres à la créature ;
- le 403 avant le FIRE, avec reste = total ;
- la récompense au maître ;
- l'absence de suivi pendant l'incantation et l'annulation par une attaque ;
- le refus en CASTING avec la créature pour lanceur, et les codes de refus ;
- le refus d'une créature morte.

**Non vérifié** :
- le client graphique d'origine (barre de la créature, horloge de recharge, animation, double texte d'erreur) ;
- la règle officielle de puissance et de récompense des compétences de créature ;
- l'existence d'un RESULT officiel pour une demande de créature (inutile côté client).

| Contenu | Evidence ID |
|---|---|
| FUN_0096b840 (envoi du 400) / FUN_00949030 | `ev_37dc7a953bafa9ac1ab3a63437f0045c7649f186895711bdb6039a78cbefc4bd` / `ev_51e0dbfe53fa01e80efaac8758f23b0c36d5922cccce296d7b4d98d565994984` |
| FUN_006d1cc0 (contrôles) / FUN_0079c590 (IHM) | `ev_2acc253216d9b35356341a887d88f40ebc6b8ebb9cea26de41195edaf239bee7` / `ev_eefb5569cbdc29b9acef9145942389a53d06d9b92ba211d73aac562d272c37fb` |
| FUN_006c6f40 (choix de la cible) | `ev_5c199628760abb273596175836e2c55cd2bf085fe369419f4ddabb738d2431ee` |
| FUN_006b0020 / FUN_006b06d0 (RESULT au personnage, 401 au lanceur) ; objMgr+0xbc | `ev_7ed1327e53d4ae169e3b429f855cbc479d58029bc420d335dc665cc705e893ae` / `ev_0ec12f9a57d226ead4e4e77544a00fa6e7026c4d2706d880083f73812741d74d` |
| FUN_00a47720 ; FUN_00965e70 (vfunc 0x284 de la créature) | `ev_d9426ceeab1e687619ba6db956708258a48ce8ac001f6f6af823c049b5b0ff3e` / `ev_d8f67b2ab280a34bf86f37df8088e335178f954fbbf892eef6d11b53f5d3260d` |
| Machines d'état FUN_009486c0 (créature) / FUN_009457f0 (joueur) | `ev_25844b6ba406d15ee1da673b9462d3c44e9f69817658f8ec246173d96ab23a90` / `ev_7337f12b022cc02fa4b8ffb8ac75c42af99e289aae5c84c17647881e77adda92` |
| FUN_006da6a0 (PV / PM du lanceur) ; FUN_0094f830, FUN_009e30f0, FUN_0070d830 | `ev_ba17d66adf24a5fcf1ee8fcf3fffced4685779bf1fac6b36d4eb0396aa522d77` / `ev_2818c00c6c9cdf1bc9b5b49d3036104d31b8a4ea1b68f788455e917bb3eaff6f` |
| FUN_00a29bf0, FUN_006cf6b0 (RESULT) ; FUN_00a2a7f0 (parseur 401) | `ev_fd14f09a81f22b2250d4a8cf26a959b080df6f3eb3bc7442fd629e7e0045222c` / `ev_a32d7acc23c566a3e78f2f3a10a1c713e3fb67cd04d306aa794349b89fb65b12` |
| FUN_006d27c0 (403 de la créature) / FUN_006cff80 (CAST / FIRE de la créature) | `ev_def122cd90aaa20f8703169e9d6899ba80c06935fa62b2b8efeb974551bfbee2` / `ev_257767ecece06a5a34b87081934f28a4132f1fc32a3a9b5fdce25b95ee1d66fc` |
| Slots FUN_0070c850, FUN_0070d840, FUN_0070c5b0 / tick FUN_0070d4e0 | `ev_156e7d66aff974a2ab30bbbb782d225d10f0a0c455fc3ffb48f7112b89b41619` / `ev_40e1498e215b3132a8d33f04e295c544b5dd9ee6447b201cef0fab7e3153a435` |
| Horloges FUN_0076d060, FUN_007707f0 / FUN_0076fd00 | `ev_183b857711c20f1fb93bd45b6ac391f222e588c988add2574bedea862ddc05a6` / `ev_fbb47acd092b1cad4d61a905ae25920f07e633b742df67d8018ecdf58a096bd1` |
| Gestionnaire d'IHM FUN_009d3db0 (texte d'erreur) | `ev_d42a0d4beff30d3000d70a310f2b66179881c75bed853a2a19e7a50e3b5ef74f` |
| Relecture FUN_006b0020, FUN_0070c850, FUN_0070d840 | `ev_6e078de1a1da72bb91cc25e01cf6479826b33a5ecefe96de7d41c68f63811181` |

## 20. Création d'objets par la créature (effet 9001, 2026-12-09)

### 20.1 Constats

- **Données** (db_skill, lecture des tables libres) [O] :
  - 73 lignes d'effet 9001, dont 72 valides (64812 ne l'est pas) ;
  - toutes actives, inoffensives, sans cible à choisir (`is_need_target` 0, `target` 1, `uf_self`, `tf_summon`). Elles
    ont une incantation de 5 s, une portée de 1, aucun état et `cool_time_group_id` 0. Le client vise donc la créature
    elle-même (FUN_006c6f40, §19.1) ;
  - seul le premier couple sert : v5..v20 sont nuls partout, `cost_item_count_per_skl` aussi ;
  - 36 « Création : <matériau> » (45801–45829, 48005, 48035, 48065, 48095, 48133, 48155, 48175) :
    - 1 000 PM, aucun objet consommé ;
    - recharge de 64 800 − 21 600·L s, soit 12 h au niveau 1 et 6 h au niveau 2 ; 48175 : 43 200 s fixes ;
    - un objet 691201 et suivants, le même à tous les niveaux (v2 = 0) ;
  - 34 « Création : Potion de … » (45901–45929, 48012, 48040, 48069, 48099, 48135) :
    - 2 000 PM, recharge de 3 600 s ;
    - `cost_item` 100002 « Potion Equipée » ×1 ;
    - potion v1 (691101 et suivants), puis la même « Niv. 2 » 33 rangs plus loin (v2 = 33 ; Cube 45928 : v2 = 1) ;
  - 48160 et 48179, hors de tout arbre de créature :
    - mêmes valeurs, mais `cost_item` 800102 « Flacon Vide Niv. 1 » ×1 ;
    - objets sans rapport avec leur nom : 48160 « Potion de Mephisto » crée 691134 « Potion de Panthère Niv. 2 »,
      48179 « Potion d'Amarylis » crée 691135 « Potion de VolatÎle Niv. 2 ». Données inachevées [D].
- **Objets consommés** :
  - 100001 « Flèches Equipées » et 100002 « Potion Equipée » sont du groupe 98, `wear_type` 1, avec pour info-bulle
    « Type de paramètre utilisé à l'interne seulement. Création Interdite. » [O tables] ;
  - les flacons vides 800100, 800102 (« Niv. 1 ») et 800104 (« Niv. 2 ») sont du groupe 97. Info-bulles de 800102 :
    « Utilisé pour la création d'une Potion de Créature. » ; de 800104 : « … de niveau 2. » [O tables] ;
  - aucun des identifiants 100001, 100002, 800100, 800102, 800104 et 691101 n'apparaît comme constante 32 bits dans
    les sections exécutables du client [O balayage]. Le sens du coût n'est donc connu que du serveur ;
  - hypothèse [?] : 100002 désignerait le flacon du niveau de la compétence (800102 au niveau 1, 800104 au niveau 2).
    Elle n'est pas retenue faute de preuve.
- **Info-bulle** [O] :
  - texte db_string 2 000 009 001, avec trois couples (objet `v1+v2·slv`, quantité `v3+v4·slv`), (v5..v8), (v9..v12) ;
  - chaque couple n'est affiché que si l'objet existe et que la quantité est non nulle ; ligne $1588
    « Création de #@item@# #@value@# » ;
  - `slv` (CSkillExValueSkillLv, vtable 0xd3af40, FUN_006ee970) lit le niveau du couple {fiche, niveau} posé par
    FUN_006ebb10. Ce couple est en contexte +0x30, ou en +0x34 pour une compétence liée, évaluée au niveau 1 ;
  - FUN_006ebb10 n'a aucun appelant direct : sa seule référence est l'emplacement de vtable 0xd3b29c. Le niveau que
    l'info-bulle lui passe n'est pas établi [?].
- **Règle du niveau** [D] : les tables ne concordent qu'avec **objet = v1 + v2·(niveau − 1)** :
  - 45901 crée 691101 « Potion de Panthère » au niveau 1 et 691134 « Potion de Panthère Niv. 2 » au niveau 2 ;
  - avec `v1 + v2·niveau`, le niveau 1 donnerait déjà « Niv. 2 », et le niveau 2 691167 « Potion de Cube », la potion
    d'une autre créature ;
  - même règle pour la quantité : v4 = 0 partout, donc sans effet.
- **Client** [O] :
  - la demande de la créature (FUN_006d1cc0, §19.1) ne contrôle ni l'objet consommé ni la place dans le sac ;
  - un FIRE sans impact ne joue que le mouvement de fin (`skill_protocol.md` §2.1) ;
  - les objets n'arrivent que par TS_SC_INVENTORY (207), TS_SC_UPDATE_ITEM_COUNT (255) et TS_SC_DESTROY_ITEM (254)
    (`item_protocol.md`).

### 20.2 Implémentation RappelzCore

| Élément | Choix |
|---|---|
| Fiche | `SpellKind::CreateItem` (`rz-rappelz`). Trois couples lus : objet `v1+v2·(L−1)`, quantité `v3+v4·(L−1)` tronquée. Un couple est ignoré si l'objet n'est pas un entier positif ou si la quantité est nulle ; il en faut au moins un. Objet consommé : `cost_item` × (`cost_item_count` + `cost_item_count_per_skl`·L, comme les PM) **[D]** |
| Refusées | les 34 compétences à `cost_item` 100001 ou 100002 (sens inconnu) : CASTING en erreur 6 et « Compétence de créature pas encore prise en charge. » |
| Demande | celle de la créature (§19.2), qui doit se viser elle-même. Refus (code 6 et message) si un objet créé ou consommé est inconnu, si l'objet consommé manque dans le sac (porté ou à l'entrepôt, il ne compte pas), s'il manque un emplacement libre par objet créé, ou pendant un échange. Lancée par le joueur pour lui-même : « Compétence réservée aux créatures. » |
| Déroulement | celui du §19.2 : CASTING de 5 s, 403 avant le FIRE, FIRE sans impact, PM de la créature. Au FIRE, le monde transmet la création à la session du maître (`WorldEvent::Created`). Elle revérifie le sac, retire l'objet consommé (254 ou 255), puis crée chaque objet dans une nouvelle pile (207), en base d'abord. Si la revérification échoue, rien n'est créé, le maître reçoit « Création impossible : … », et PM et recharge restent dépensés **[D]** |
| Recharge | durées admises jusqu'à 24 h (une heure pour l'incantation et les états). Recharge en mémoire, propre à la créature : elle survit au renvoi et à la reconnexion, pas au redémarrage du serveur |
| Non fait | coût 100001 / 100002 ; ajout à une pile existante (le serveur n'empile jamais) ; texte de réception (aucun n'est établi) |

Validation sur la MariaDB de test isolée, avec `rz-bot --summon --creature-cast … --creature-self` (nouvelle option :
la créature se vise elle-même dès son apparition) :
- **Yéti** (carte 2 au niveau 100, 1 040 PM, 45805 au niveau 1 dans `pet_spell`) :
  - CASTING de 500 cs sur elle-même ;
  - 403 type 0 avant le FIRE : 45805, total 4 320 000, reste 4 320 000 ;
  - FIRE : PM de la créature à 40, puis 207 avec 691205 « Fourrure de Yéti » ×1, enregistré en base (emplacement 30) ;
  - relance immédiate : erreur 21 (PM) ;
  - reconnexion 35 s plus tard et nouvelle invocation, PM pleins : le 403 de connexion porte le reste (4 315 793), et
    la relance est refusée en erreur 22.
- **Médor** (carte 3 au niveau 200, 2 040 PM, 48160 et 45901 dans `pet_spell`) :
  - 48160 sans flacon : erreur 6 et « Objet requis manquant. » ;
  - après `.additem 800102` : CASTING de 500 cs, 403 (48160, 360 000), FIRE avec PM à 40, TS_SC_DESTROY_ITEM du flacon,
    puis 207 avec 691134 ×1. En base, le flacon est supprimé et la potion créée ;
  - 45901 : erreur 6 et « Compétence de créature pas encore prise en charge. ».
- Données remises à leur état d'origine après le test (cartes, `pet_spell`, sac, personnage).

Tests unitaires :
- `real_skills_follow_the_client_formulas` : 45801, 48160 aux niveaux 1 et 2, 45901 et 45928 refusées ;
- `creation_follows_the_item_numbering` : couples, quantités, coût, recharge de 12 h ;
- `creation_needs_known_items_the_cost_in_the_bag_and_free_slots` : sac, objets portés ou à l'entrepôt, sac plein ;
- `creature_creation_fires_on_itself_without_impact_and_asks_its_master_for_the_items` : cible, FIRE sans impact,
  événement au maître, recharge.

**Non vérifié** :
- le client graphique d'origine (animation, info-bulle, affichage de l'objet reçu) ;
- le niveau passé à l'info-bulle (niveau ou niveau − 1) ;
- ce que le serveur d'origine consomme pour 100001 / 100002 ;
- le moment de son contrôle du sac (demande ou FIRE) et ses codes de refus.

| Contenu | Evidence ID |
|---|---|
| FUN_006ee970 (`slv`) | `ev_3f12ea301df6be16baed74ce0a43ba44bfd50d0ca6d64ced806c455bac2c4523` |
| FUN_006ebb10 (contexte de l'info-bulle) / sa seule référence 0xd3b29c | `ev_d9b87f82e2a9b14af4d15ed0be80330cf51476c76f92d6f483f815b88a27b730` / `ev_825cd90cd95109bf96c2374c1d1a1cba2bf09ceaa97b924fd4b83b3120d264a5` |
| FUN_006d1cc0 / FUN_006c6f40 | voir §19 |

## 21. Soins et bénédictions des créatures et sur les créatures (2026-12-13)

### 21.1 Constats

- **Choix de la cible par le client** (FUN_006c6f40, appelée par FUN_006d1cc0 pour le joueur comme pour la créature, §19.1) [O] :
  - `is_need_target` (rec+0xd) ≠ 1 : la cible est le lanceur, donc la créature pour une compétence de créature ;
  - pas de cible sélectionnée : le lanceur si la compétence est une bascule (rec+0xf), ou si elle est bénéfique (rec+0xc = 0)
    avec `tf_avatar` (rec+0xc0) ou `tf_summon` (rec+0xc1). Sinon, si une option du client vaut 1 (+0x298), le monstre le plus
    proche à 360 (FUN_006ad3b0) ; sinon refus ;
  - compétence bénéfique et cible sélectionnée : refus si `is_corpse` (rec+0xe) ne correspond pas à l'octet +0x630 de la cible
    (mort [D]). Si vtbl+0x280 de la cible est faux, la cible est gardée selon son type (FUN_00954980) :
    - 4 (créature) : toujours ;
    - 0 (personnage) : si `tf_avatar` ou `tf_summon` ;
    - 3 (monstre) : si `tf_monster` (rec+0xc2) ;
  - si vtbl+0x280 est vrai : la cible est gardée si elle est du groupe (FUN_006f71d0) ou de la guilde (vtbl+0x54) et que le bit
    0xb de FUN_00954ed0 est le même pour elle et pour le lanceur. Sinon :
    - `tf_avatar` : l'objet désigné par vtbl+0x228 du lanceur, à défaut le lanceur ;
    - `tf_summon` et lanceur de type 4 : le lanceur, c'est-à-dire la créature elle-même ;
    - sinon refus (texte 307) ;
  - types d'objet : FUN_00954980 rend 2 pour un objet au sol (`ground_item_protocol.md`) ; 0, 3 et 4 se déduisent des branches
    ci-dessus [D] ;
  - `uf_self`, `uf_party`, `uf_guild`, `uf_neutral` et `uf_purple` n'ont aucun lecteur ici ; seul `uf_enemy` (rec+0xbf) sert, pour
    les compétences nuisibles. Le client n'envoie qu'une cible : **la zone et le filtrage fin appartiennent au serveur** ;
  - rectification de `skill_protocol.md` §5.3 : la « redirection sur la créature si `tf_summon` » ne vaut que pour une créature qui
    lance la compétence. Le client ne redirige jamais un joueur vers sa créature.
- **Données** (db_skill, tables libres ; compétences actives, valides et bénéfiques des effets 301, 302, 501, 521) [O tables] :
  - champ `target` (rec+0xc7), sur 386 lignes : 1 (193), 2 (124), 51 (11), 101 (6), 102 (19). Codes plus rares : 31 (18), 21 (4),
    45 (4), 32 (3), 3 (2), 4 et 6 (1 chacun) ;
  - 102 n'apparaît qu'avec `is_need_target` = 0 ; 51 aussi, sauf une ligne. Les 6 lignes en 101 ont `is_need_target` = 1 ;
  - ces 6 lignes en 101 sont des compétences de créature. 45131, 45526 et 45527 posent les états 12661, 145525 et 145526 : ils
    sont dans la table des états, mais d'un genre que `StateBook` ne prend pas en charge. 45129, 45132 et 48233 coûtent des PV ;
  - rayon de zone : v6 pour 302, v11 pour 521 (info-bulles, `skill_protocol.md` §8.2) ;
  - 18 compétences de créature entre 46001 et 46021 (11 en 302, 7 en 521) consomment un matériau de créature (`cost_item` 691201
    à 691218, ×1). Aucune des 10 lignes 521 n'est prise en charge.
- **Impacts joués** (`skill_protocol.md` §3.3–3.4) [O] :
  - un soin (ADD_HP) n'est joué qu'en 401 à une seule cible ou en 411 ;
  - en 401 à plusieurs cibles, l'acte i ne joue l'impact i que s'il est de type 0, 1, 2, 10 ou 23 ; en 301, seul l'impact 0 est
    joué, et jamais un soin. Les RESULT (10) d'une bénédiction sont donc joués ;
  - sans impact joué, la file PV du lanceur reste en attente jusqu'à un 509 ou un CASTING de ce lanceur ; un 509 vide la file de
    son handle ;
  - un 509 avec le handle d'une créature du joueur met à jour sa fiche, que le joueur la voie ou non (§13.1).

### 21.2 Implémentation RappelzCore

| Élément | Choix |
|---|---|
| Fiche | soins (`SpellKind::Heal`, effets 501 et 521) et bénédictions (`SpellKind::Bless`, effets 301 et 302 inoffensifs sans états supplémentaires) portent leurs bénéficiaires (`Allies`, `rz-rappelz`) : une portée et les drapeaux `uf_self`, `uf_party`, `uf_neutral`, `tf_avatar` et `tf_summon`. Il faut `tf_avatar` ou `tf_summon` |
| Portée | selon `target` **[D]** : **1** la cible de la demande ; **2** une zone autour d'elle ; **51**, sans cible à choisir, une zone autour du lanceur ; **101** le maître de la créature, quelle que soit la cible demandée ; **102**, sans cible à choisir, le lanceur et son maître. Rayon : v6 (302), v11 (521), à défaut `cast_range` pour 51, × 12, admis de 1 à 50. Autres codes refusés |
| Bénéficiaires | type d'abord : personnage si `tf_avatar`, créature invoquée si `tf_summon`. Puis le lien avec le lanceur : même maître (la créature, son maître et ses autres créatures) si `uf_self` ; groupe du maître si `uf_party` ; tout autre si `uf_neutral` **[D]**. Vivants et sur la même couche |
| Zone | centre = cible de la demande ; bénéficiaires vus par le maître du lanceur (ou le lanceur lui-même), la cible d'abord, puis du plus proche au plus lointain, 50 au plus |
| 102 | le lanceur, puis son maître s'il est vivant et voit sa créature **[D]** |
| Lancement | par le joueur (§16 de `skill_protocol.md`) ou par la créature (§19.2, `creature_skills.rs` ouvre soins et bénédictions). Cible choisie contrôlée à la demande : type, lien, portée, visibilité, couche |
| FIRE | un ADD_HP (13 octets : PV finaux, montant) par soigné, ou un RESULT de genre 10 (état posé ou non) par béni ; compteurs selon `skill_protocol.md` §3.4 |
| Soin | montant de la règle du joueur, d'après la puissance du lanceur (§19.2 pour une créature) et les PV max de chaque bénéficiaire ; plafonné aux PV max |
| PV affichés | soin joué par le client (401 à une cible, 411) : 509 pour ceux qui voient le soigné sans voir le lanceur, et fiche de la créature chez son maître. Soin non joué (301, 401 à plusieurs cibles) : 509 avec le montant à tous ceux qui voient le soigné et au maître d'une créature, plus un 509 du lanceur s'il n'est pas soigné, pour vider sa file PV |
| États | posés sur une créature comme sur un joueur : 505 à l'entourage et au maître, renvoyés à l'apparition de la créature, retirés à son renvoi. Leurs bonus valent pour l'attaque et la défense de la créature, pas pour ses PV et PM max **[D]**. Les soins périodiques d'un état s'appliquent aux créatures, et la fiche suit |
| Total | compétences des arbres de créature lançables : 182 sur 477 (146 avant ce lot), dont 8 soins et 28 bénédictions. Arbres de métier : 38 bénédictions (19 avant) et 8 soins (7). Toute la table : 420 compétences actives prises en charge au niveau 1 (321 avant) |
| Non fait | 101 (aucune compétence ouverte) ; 521 (aucune ligne prise en charge, 7 coûtent un matériau) et les 302 de créature à matériau ; `uf_guild` et `uf_purple` ; soin réservé aux créatures (`tf_summon` seul) lancé par un joueur sur lui-même : refusé, sans redirection vers sa créature |

Validation sur la MariaDB de test isolée, avec `rz-bot`. Nouvelles options : `--creature-on-master` (la créature vise son
maître), `--cast-creature` (le joueur vise sa créature) ; avec `--summon`, `--cast-self` attend l'apparition de la créature.
- **Yéti** (carte au niveau 100 : 2 080 PV, 1 040 PM ; Rcore ramené à 200 PV) :
  - 48225 sur lui-même : CASTING de 200 cs, puis FIRE à 2 impacts (2 cibles × 1 acte). Soin de 0 sur le Yéti (PV pleins) et
    de 665 sur Rcore (497 → 1 162) ; PM de la créature 1 040 → 775 ;
  - 401 à deux cibles, donc soin non joué : 509 du Yéti, puis 509 de Rcore avec le montant 665 affiché. Relance refusée en
    erreur 22 ;
  - 45108 sur son maître (cible choisie) : FIRE sans incantation, un impact, soin de 148 (PV 645), PM 919. Soin joué : aucun
    509 pour Rcore.
- **Médor** (niveau 100) :
  - 45710 (zone de 120, étape 301) : CASTING de 100 cs, puis FIRE à 2 impacts RESULT. État 145709 niveau 8 (1 000 cs) posé sur
    Médor et sur Rcore ; PV max de Rcore 1 980 → 2 013 pendant l'état ;
  - 48237 (102) : FIRE à 2 impacts, état 145013 niveau 1 (1 100 cs) sur Médor et sur Rcore.
- **Rcore** :
  - 4201 sur son Yéti (niveau 10), qui combat un Loup de Ullr posé par `.spawn` : soin de 9 (271 → 280), puis de 8 à la relance
    (272 → 280). Après chaque FIRE, la fiche du Yéti (509) part au maître ; PM 160 → 105 ;
  - 4201 sur lui-même (créatures seulement) : refus, « Cible invalide ou hors de portée. » ;
  - 2621 (zone de 72 autour de lui), Yéti invoqué : FIRE à 2 impacts, état 1014 niveau 10 (360 000 cs) sur Rcore et sur le Yéti.
- Aucun avertissement ni erreur du serveur. Données remises à leur état d'origine (cartes, `pet_spell`, réglages, personnage,
  monstre posé).

Tests unitaires :
- `real_skills_follow_the_client_formulas` (`rz-rappelz`) : portées et drapeaux de 48237, 45710, 4201, 45108, 63204 et 48225 ;
  46005, 46021 et 45131 refusées ;
- `creature_heals_itself_and_its_master_with_shown_vitals` ;
- `zone_bless_reaches_own_side_then_the_party_and_stays_on_the_creature` ;
- `player_heals_creatures_by_flags_and_the_master_card_follows` ;
- `master_reach_aims_at_the_master_and_only_from_a_creature` ;
- `periodic_heal_on_a_creature_updates_its_card`.

**Non vérifié** :
- le client graphique d'origine (animations, nombres affichés, icônes d'état sur la créature, fiche) ;
- les règles officielles des bénéficiaires (`uf_*`), du centre et du rayon des zones, et du nombre de cibles ;
- la condition officielle pour le maître dans 102 (vie, distance, visibilité) ;
- la puissance officielle des soins de créature, et l'effet des états sur les PV et PM max d'une créature.

| Contenu | Evidence ID |
|---|---|
| FUN_006c6f40 (choix de la cible), pseudo-code / assembleur | `ev_31775c2d90cdc9a0376363fe09a03a9ed159745f92dfcce68aa2312def4b4b16` / `ev_04c0e8d7fb6a0edbc1caba247e834486c238ca8e0b2f1e38becae5a9bbb568b2` |
| Impacts joués, file PV | voir `skill_protocol.md` §3.3–3.4 |
| 509 d'une créature (fiche, kind 0x37) | voir §13.1 |
