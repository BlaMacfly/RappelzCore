# Apprivoisement — client Rappelz NoLimits (SFrame.exe)

Analyse **statique** (Ghidra 12.1.4 via REA) de `Rappelz NoLimits\SFrame.exe`, SHA-256
`27f42fc8f6b08df8c239640b938d601aeaebb7b3db0c89fc47755325a98a410d`. SFrame.exe n'a jamais été exécuté. Conventions de
`summon_protocol.md` : [O] observé dans l'assembleur, les octets ou les tables, [D] déduit.

Apprivoiser, c'est remplir une **carte de créature vierge** en charmant puis en tuant le monstre correspondant. Le client
ne contient que l'affichage : la règle (chance, carte consommée ou non, durée) n'y est pas. Côté réseau, trois éléments
interviennent : la compétence (TS_CS_SKILL / TS_SC_SKILL), un paquet d'effet (TS_SC_TAMING_INFO) et trois annonces
passées par le canal de groupe.

## 1. Données

- [O] `Monster.dbc` : `taming_id` (+0xa4), `creature_taming_code` (+0xa8), `taming_percentage` (+0xac, f32) et
  `taming_exp_mod` (+0xb0, f32) (`rdb_format.md`).
  - 5 764 monstres sur 7 940 ont un `taming_id`. Ses 143 valeurs distinctes sont toutes des ids de `Creature.dbc`.
  - `taming_percentage` va de 0,01 à 0,5. Exemples : Loup de Ullr (719) → Loup Bleu (2901) à 0,375 ; Chat Sauvage →
    2901 à 0,25.
  - `creature_taming_code` n'est presque jamais une créature : 6 valeurs sur 292. Il n'est pas utilisé.
  - `taming_exp_mod` vaut 2, 3 ou 4. Il n'est pas utilisé.
- [O] `Creature.card_id` désigne l'objet carte de la créature. Sur les 143 créatures apprivoisables :
  - 33 ont une carte propre (Loup Bleu → 540053 « Carte de Loup », Blanc Dragonnet 10540 → 540037…) ;
  - 110 ont la « Carte d'Appropriation de l'âme [Unique] » (540203). Les cartes d'âme 540200 à 540204 ont
    `summon_id` 0.
- [O] Compétences d'effet **603** :

  | Compétence | Incantation | Coût en PM | Recharge | Portée | Bonus | SkillStage |
  |---|---|---|---|---|---|---|
  | 4003 « Apprivoisement » | 5 s | 80 + 20 par niveau | 1 s | 20 (× 12 unités) | v1 = 0,06 ; v2 = 0,03 | 401 |
  | 4004 | 1,5 s | 0 | 5 s | 20 (× 12 unités) | v1 = 0,06 | 401 |

  Les deux compétences sont nocives et visent un monstre (`target` 1, `is_need_target` 1, `tf_monster` 1). La 6908
  porte aussi ce nom, mais `is_valid` = 2, `effect_type` = 0 et elle n'a pas d'étape.
- [O] Le contrôle d'incantation du client (FUN_006d1cc0, `ev_c0e4ee3d84831318d79f690a87097f592d8ac53bf3c9714bd4b65aaaf0fcfe5b`)
  n'a rien de propre à 4003. Seules 4001 et 4002 exigent une carte ; 4003 suit le chemin générique « cible monstre ».

## 2. TS_SC_TAMING_INFO (310), serveur → client, 16 octets

`+7 u8 mode ; +8 u32 dompteur ; +0xc u32 cible`. Le gestionnaire du monde FUN_006b2130 le traite au cas 0x2e
(`ev_55c946ab6bacc16907e8bb465e1c8b5b0dcdecb30aa9e576ecd1472cc4c313ae`).

| Mode | Effet client [O] | Sens retenu [D] |
|---|---|---|
| 0 | crée un SGameTamingEffect sur la cible (FUN_006bf570 → constructeur FUN_006bbf10, vtable 0xd3046c) | charme posé |
| 1 | retire l'effet (FUN_006bf970) | charme levé sans résultat |
| 2, 3 | retirent l'effet puis envoient un événement d'interface (vtbl+0x50) | réussite, échec |

[O] Le drapeau monde+0x128 vaut 1 au mode 0 et 0 sinon.

## 3. Annonces : TS_SC_CHAT, expéditeur `@PARTY`, type 100

[O] Le lecteur des textes de groupe FUN_008d13a0 (`ev_8375dbb5219df36548b16b38686694aeb6f00c1746c03892d18e81ac212db4bf`)
reconnaît trois commandes. Il passe le second jeton tel quel au texte affiché (FUN_007b2820), comme pour
`LOGOUT|nom`.

| Texte | db_string | Affichage |
|---|---|---|
| `TAMING_START|nom` | 327 | « La créature #@creature_name@# est sous le charme. » |
| `TAMING_SUCCESS|nom` | 328 | « Vous avez apprivoisé : #@creature_name@# ! » |
| `TAMING_FAILED|nom` | 329 | « Vous n'êtes pas parvenu à apprivoiser : #@creature_name@#... » |

## 4. Refus : CASTING avec erreur

Un refus visible passe par TS_SC_SKILL CASTING avec l'erreur en +0x34 (`skill_protocol.md` §2). FUN_009e30f0
(`ev_d9f1c4bb6cb0402a08be48d4ca97a5e2fabd043b139d6605c33481bc13054909`) affiche alors le texte de l'erreur. Pour
l'apprivoisement [O] :

| Code | Nom (table 0xe98fe8) | Texte affiché |
|---|---|---|
| 70 | RESULT_ALREADY_TAMING | 7925 « L'apprivoisement est déjà en cours. » |
| 90 | RESULT_ALREADY_TAMING | 7922 « Cette créature ne peut être apprivoisée. » |
| 91 | RESULT_NOT_TAMABLE | 743 « Vous êtes déjà en train d'apprivoiser ce monstre. » |
| 92 | RESULT_TARGET_ALREADY_BEING_TAMED | 7923 « Cette créature est déjà engagée dans un combat, vous ne pouvez l'apprivoiser. » |
| 93 | RESULT_NOT_ENOUGH_TARGET_HP | 7926 « Vous ne possédez pas la carte correspondante… (Ne peut être apprivoisée avec une Carte d'Appropriation de l'âme) » |
| 94 | RESULT_NOT_ENOUGH_SUMMON_CARD | 7927 « … (Rareté de la carte inadéquate) » |
| 95 | RESULT_NOT_ENOUGH_SOUL_TAMING_CARD | aucun texte |

[O] Les entrées 70 et 90 de la table de noms pointent sur la même chaîne (0xd8f578). Les noms des codes 90 à 95
semblent décalés d'un cran par rapport aux textes (`ev_c3d2b9b61a5562b804a4fc202a2b34474309db58e73e186c40177027507aaf0a`,
`ev_d55f280ea9bf9fd92a7a1ed9abc5629bf281d45325668a2ba05b1a2eebebda0a`). Le serveur choisit donc ses codes **d'après le
texte affiché**. Deux textes n'ont aucun code : 7921 (carte manquante, sans précision) et 7924 (« Un autre joueur est
déjà en train d'apprivoiser cette créature »).

## 5. RappelzCore

| Pièce | Rôle |
|---|---|
| `shared/rz-rappelz/src/spells.rs` | effet 603 → `SpellKind::Taming`, bonus = v1 + L·v2 |
| `shared/rz-proto/src/msg_game.rs` | `ScTamingInfo` (310), modes `taming_mode` |
| `shared/rz-proto/src/party_text.rs` | `taming(Start / Success / Failed, nom)` |
| `RappelzCore/worldserver/src/taming.rs` | contrôles, charme, tirage, annulations |
| `spells.rs`, `summons.rs`, `world.rs` | FIRE, refus par CASTING, carte remplie, crochets mort / départ / tick |

Règles (celles marquées [D] sont des choix du serveur, faute de règle dans le client) :

- **Cartes vierges** (`Rappelz.BlankCreatureCards = 1`, valeur par défaut). Une carte neuve n'a plus de créature
  (`summon_code` 0). Elle se remplit en apprivoisant. Avec 0, l'ancien comportement revient : la créature
  `Item.summon_id` est créée d'office au niveau 1. Les cartes déjà remplies ne changent pas.
- **Contrôles avant l'incantation**, dans cet ordre :
  1. le monstre vit et a un `taming_id`, sinon 90 ;
  2. le lanceur n'a pas déjà un charme en cours : 91 si c'est le même monstre, 70 sinon ;
  3. le monstre n'est pas déjà charmé par quelqu'un d'autre, sinon 70 ;
  4. le monstre n'a pas de cible et ses PV sont pleins, sinon 92 ;
  5. le sac contient une carte vierge `Creature.card_id`, sinon 93. Les cartes d'âme sont refusées par 93, leur règle
     n'étant pas connue [D].

  Le refus est envoyé par CASTING (erreur) au seul lanceur, puis par TS_SC_RESULT(400, code).
- **FIRE** : les contrôles sont refaits. S'ils échouent, le serveur envoie CANCEL, sans coût ni recharge. Sinon, il pose
  le charme :
  - impact RESULT (succès, genre 0) ;
  - TAMING_INFO mode 0 pour ceux qui voient le monstre, et toujours pour le dompteur ;
  - `TAMING_START|nom du monstre` au dompteur.

  Le monstre prend le dompteur pour cible [D].
- **Mort du monstre**, quel que soit le tueur [D] : la chance vaut `taming_percentage` + v1 + L·v2, bornée à 0..1 [D].
  - Réussite : mode 2 et `TAMING_SUCCESS|nom de la créature`. La carte reçoit la créature (`character_pet`,
    niveau 1, nom de `Creature.dbc` coupé à 18 caractères), puis le serveur envoie 301 et la carte avec son
    `summon_code`.
  - Échec : mode 3 et `TAMING_FAILED|nom`. La carte reste vierge [D].
  - L'EXP du monstre est l'EXP ordinaire ; `taming_exp_mod` n'est pas appliqué.
- **Charme levé (mode 1)** :
  - le dompteur quitte le monde, meurt ou n'est plus le même personnage ;
  - le monstre n'a plus de cible (abandon, retour) ;
  - la carte réservée quitte le sac ;
  - 60 s se sont écoulées sans mort [D].
- À la connexion, l'inventaire part avant les fiches de créature : chaque carte remplie est renvoyée après son 301,
  avec son `summon_code`.

## 6. Essai réel (MariaDB 3310, rz-bot)

Le compte de test rtest/Rcore est niveau 20 et MJ. rz-bot a reçu de nouvelles options :
- `--cast-on <id>` : vise les monstres de cet id `Monster.dbc` ;
- `--then-attack` : attaque la cible après le FIRE ;
- `--summon-code <créature>` : invoque cette créature.

Il journalise aussi TAMING_INFO (`[apprivoisement]`), l'erreur de CASTING et le `summon_code` des objets.

1. Rcore apprend 4003 (`.learn 4003 1`) et place un Loup de Ullr (`.spawn 719 5`). Sans carte, 4003 est refusée :
   `CASTING refusé : erreur 93`.
2. `.additem 540053` : la Carte de Loup arrive vierge (`créature 0`). Rcore lance 4003 et le serveur répond :
   - `CASTING 500 cs` ;
   - TAMING_INFO mode 0 et `TAMING_START|Loup de Ullr` ;
   - FIRE (RESULT, PM 140).

   Rcore attaque ensuite le loup jusqu'à sa mort. Premier essai : mode 3 et `TAMING_FAILED|Loup Bleu`, la carte reste
   vierge. Deuxième essai : mode 2 et `TAMING_SUCCESS|Loup Bleu`, puis 301 « carte → créature 2901 Loup Bleu niveau 1 »
   et la carte avec `créature 2901`. En base, `character_pet` a une ligne pour cette carte (entry 2901, niveau 1). Un
   premier passage avait demandé 8 essais : 6 échecs, un refus faute de PM (« PM insuffisants »), puis la réussite.
3. Reconnexion : 301 pour le Loup Bleu, puis la carte renvoyée avec `créature 2901`. `--summon-code 2901` invoque le
   Loup Bleu (ENTER de type 4, créature 2901).
4. Nouveau 4003 sans autre carte vierge : erreur 93. Rtwo, qui n'a pas la compétence : « Compétence non apprise. »

Aucune erreur dans le journal du serveur. Les refus 70, 90, 91 et 92, l'échec à chance nulle et les annulations (abandon
du monstre, carte partie) sont couverts par le test `taming_charms_a_monster_and_resolves_on_its_death`.

**Non vérifié** :
- le client graphique d'origine : affichage de l'effet, fenêtre de résultat, mise à jour de l'icône de la carte par un
  ITEM_INFO renvoyé ;
- les cartes d'âme et `creature_taming_code` ;
- la règle officielle de chance, de durée et de perte de carte.
