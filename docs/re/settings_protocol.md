# Réglages du client (raccourcis, touches) — client Rappelz NoLimits (SFrame.exe)

Analyse **statique** (Ghidra 12.1.4 via REA) de `Rappelz NoLimits\SFrame.exe`, SHA-256
`27f42fc8f6b08df8c239640b938d601aeaebb7b3db0c89fc47755325a98a410d`. SFrame.exe n'a jamais été exécuté. Conventions de
`summon_protocol.md` : [O] observé dans l'assembleur ou les octets, [D] déduit, [?] non établi.

Le client garde lui-même ses raccourcis et sa table de touches. Il les envoie au serveur sous forme de chaînes, par
TS_CS_SET_PROPERTY (508), et les relit quand le serveur les lui renvoie en TS_SC_PROPERTY (507). Pour le serveur, ces
chaînes sont opaques : il doit les garder et les rendre telles quelles.

## 1. Client → serveur : TS_CS_SET_PROPERTY (508)

- [O] FUN_006c4c90 construit le paquet (`ev_f9aa193583d3754f9be898c26367a54ec610308c40b7dd2bea6f19ecd2721cfe`) :
  - id 0x1fc, taille 0x17 + longueur + 1 ;
  - +7 `char name[16]`, complété par des zéros ;
  - +0x17 la valeur, terminée par NUL.
- [O] Ses appelants sont FUN_006cfc40, FUN_006cfd10, FUN_006cfde0 et FUN_006cfeb0, plus le gestionnaire de jeu
  FUN_006d2e60 (`ev_e387ed8a29b84dab1be225db21e093467779a23d79e1dc0bb8739ad1800b93f9`). Le gestionnaire contient quatre
  copies en ligne des mêmes envois, dont les noms sont construits octet par octet. Seuls quatre noms partent vers le
  serveur :

| Message interne (kind) | Nom envoyé | Fonction qui construit la chaîne |
|---|---|---|
| SIMSG_UI_SAVE_CLIENT_INFO (0x429) | `client_info` | FUN_007988e0 |
| SIMSG_UI_SAVE_QUICK_SLOT (0x526) | `quick_slot` | FUN_007996d0, liste par FUN_007992b0 |
| SIMSG_UI_SAVE_CURRENT_KEY (0x527) | `current_key` | FUN_00799030 |
| SIMSG_UI_SAVE_SAVED_KEY (0x528) | `saved_key` | FUN_00798da0 |

- [O] Ces quatre fonctions appartiennent à la fenêtre des raccourcis (gestionnaire FUN_00794a90). Chacune ne fait rien si
  l'indicateur de changement de la fenêtre (+0x4c) est nul. Sinon :
  - elle construit la chaîne ;
  - elle la compare à sa copie gardée (FUN_005f5130) : fenêtre+0x50 pour `client_info`, +0x68 pour `quick_slot`, +0x80
    pour `current_key`, +0x98 pour `saved_key` ;
  - elle n'envoie que si la chaîne a changé, après avoir remplacé la copie
    (`ev_6d1c9100055d9dc1f48e5f74848886d411de8fea98901418a275507c231d2be5` pour `quick_slot`,
    `ev_c807b4ede82b0281ce6323246ddc399d3765ef7d8af181cb721d0e483da1af65` pour les trois autres).
- [O] L'événement périodique 0x2715 de FUN_00794a90 appelle les fonctions de `client_info`, `quick_slot` et
  `current_key` ; le déclencheur de `saved_key` n'est pas identifié [?].

## 2. Formats des chaînes

Les marqueurs sont lus dans une table de pointeurs à 0xe93e28
(`ev_027aed35074839355cd1acc570ff7765899873b7045c2a20cf18c5e55f2d0a1e`). Leurs chaînes sont à 0xd3ad88..0xd3add6
(`ev_504162ef2f4763f0be5f99b8bf155b828f4c9d79c629a5ea070d847830f96804`), plus `|` à 0xd3316c
(`ev_c5ffc912e03d47c1016ff9e258b5139281aa3b66ece3d0f66bfbfaff6c1564b1`) et `,` à 0xd32170
(`ev_67dcccea45d16a449f088521719518dbe88326436c0bb5004dd6a81c03be233a`) [O] :

| Pointeur | Chaîne | Usage |
|---|---|---|
| 0xe93e28 | `\|` | fin d'enregistrement |
| 0xe93e2c | `QS=` | raccourci, ancien format |
| 0xe93e30 | `QS2=` | raccourci, format actuel |
| 0xe93e34 | `,` | séparateur de champs |
| 0xe93e38 | `CQS=` | non suivi [?] |
| 0xe93e3c / 0xe93e40 | `KMT=` / `KMT2=` | table de touches courante / enregistrée |
| 0xe93e48 / 0xe93e4c | `ENTERCHATMODE=` / `ENTERCHATMODE2=` | mode de la touche Entrée, courant / enregistré |
| 0xe93e50 | `CLIENTVER=` | version du format |

- [O] Chaque fonction de sauvegarde ajoute `CLIENTVER=` suivi de `2` (FUN_0066a200, format `%d`) et `|`. Pour
  `quick_slot`, ce bloc vient après la liste [D : la destination du dernier ajout n'est pas lue dans l'assembleur].
- [O] `client_info` vaut seulement `CLIENTVER=2|` (FUN_007988e0). Son lecteur FUN_00790800 comprend aussi `QS=`, `QS2=`,
  `KMT=` et `ENTERCHATMODE=` : les anciens clients rangeaient probablement tout dans `client_info` [D].
- [O] `quick_slot` contient, pour chacune des 96 cases occupées (fenêtre+0xb0), `QS2=<case>,<type>,<données>|`
  (FUN_007992b0) :

| Type | Données | Retrouvé à la lecture par |
|---|---|---|
| 0 objet | uid (`%I64d`, objet+0x10 = ITEM_INFO+0x08) | uid, FUN_006e5520 |
| 1 compétence du joueur | `id,niveau` | la liste de compétences du joueur (fenêtre+0x264, vtable+0x58) |
| 1 compétence de créature | `id,niveau,socket[0] de la carte` | la carte par `socket[0]` (FUN_006e5640), puis sa fiche de créature |
| 2 action | indice 0..29 | table fixe de 30 actions |
| 3 | entier | FUN_007a4480 [?] |

- [O] `current_key` est produit par FUN_00a50360 avec `KMT=` et `ENTERCHATMODE=`, puis suivi de `CLIENTVER=2|`.
  `saved_key` est produit par FUN_00a503f0 avec `KMT2=` et `ENTERCHATMODE2=`, mais seulement si FUN_00a506b0 l'autorise.
  Le format de la table de touches n'est pas suivi [?].

## 3. Serveur → client : TS_SC_PROPERTY (507) chaîne

- [O] FUN_00a29150 lit le paquet (`ev_f3aece6ec3a63aa63ed3a37125c06fec4f719750a35e6a816a2a1702661db67c`) :
  - +7 `handle`, +0xb `u8 is_number`, +0xc `name[16]`, +0x1c `i64` ;
  - +0x24 la chaîne quand `is_number` = 0.
- [O] Le nom est converti en identifiant par la table de FUN_00a1f9f0
  (`ev_fc3cd44a0380a07a5e2364203fa4bb9330b5821938ec24b4cdfc6ae45f65e531`) : 0x37 `client_info`, 0x38 `quick_slot`, 0x39
  `current_key`, 0x3a `saved_key`. Le message interne produit est de kind 0x36.
- [O] Le gestionnaire du joueur FUN_006cdd70 ignore les identifiants 0x37 à 0x3a
  (`ev_cb5ffd7cef0665789aab6491d2831bbc895fa51622e3ddeea97a2a96afeb3c3f`).
- [O] La fenêtre des raccourcis (FUN_00794a90, `ev_a92783dc2fc64e9eb362f4ef2662ce9baa0828aa635daa27dc56dd256d75e237`)
  traite le kind 0x36 seulement pour le joueur local : FUN_00722470 compare le handle au champ +0x204 de l'objet en
  fenêtre+0x258 (`ev_53d7a4997451d65160800c6bab7303d5e0f3bc1dddac315f130febcb25a84bc8`). Elle aiguille ensuite :
  - 0x37 vers FUN_00790800 ;
  - 0x38 vers FUN_007916a0 ;
  - 0x39 vers FUN_00790fb0, qui lève SIMSG_SET_KEYMAPPING (0x494) ;
  - 0x3a vers FUN_007929c0.
- [O] FUN_007916a0 lit les raccourcis :
  1. il recopie la valeur dans la copie gardée (fenêtre+0x68) ;
  2. il découpe sur `|` et traite chaque bloc : `QS2=` par FUN_00791b30 ; `QS=` par FUN_007922a0, ancien format où une
     page s'ajoute à l'indice ; `CLIENTVER=` lu par `atoi` ;
  3. il appelle la fonction de sauvegarde FUN_007996d0, puis rafraîchit la fenêtre (FUN_00795a40).
- [O] FUN_00791b30 (`ev_a16af43aa9262aac259e4f7620be49b6ec469b9c280fc9f350cebc80ff247755`) rejette une case ≥ 96, puis
  traite chaque type :
  - **objet** : objet cherché par son uid ;
  - **compétence** : 4 champs pour le joueur, si le niveau n'est pas nul et que la compétence est connue ;
  - **compétence de créature** : 5 champs. La carte est cherchée par `socket[0]` (FUN_006e5640). Le handle de la
    créature vient ensuite de FUN_00710890, qui parcourt les fiches de créature : handle de carte en +0x13, handle de
    créature en +0x17 (`ev_f0f3eb13d86056cb0d5337483a36aa90593531161da4d1489aea29753aaf48d0`).
  Une case dont l'objet, la compétence ou la carte est introuvable est abandonnée.
- [O] Objet+0x30 = ITEM_INFO+0x28 = `socket[0]` : FUN_006e3640 copie l'enregistrement TS_ITEM_INFO de 0x14b octets à
  objet+8 (même preuve). FUN_006e5640 n'a que deux appelants : les deux lecteurs de raccourcis
  (`ev_60313065d3151008c1b8c0c0a4139a16513aeb7f036a395963925eb6bdaf9a97`).
- [O] Après la lecture, FUN_007996d0 reconstruit la chaîne et la compare à la copie qui vient d'être reçue. Si une case
  a été abandonnée, les deux diffèrent et le client renvoie aussitôt la liste amputée.

Conséquences pour le serveur [D] :

1. renvoyer les quatre propriétés en chaîne (`is_number` = 0), au joueur lui-même ;
2. les envoyer **après** l'inventaire (207), la liste de compétences et les fiches de créature (301), sinon les cases
   d'objet et de compétence sont perdues, puis effacées en base par le renvoi du client ;
3. donner à chaque carte de créature un `socket[0]` non nul, propre à la carte et stable d'une connexion à l'autre.
   C'est la clé des raccourcis de compétence de créature : avec 0 partout, le premier objet trouvé serait pris.

Moment du traitement [?] :

- SGameManager::Process (FUN_009ef310, `ev_b8608924f10a476047ddf3701018a88ece8a750afbc5722a77bb1ec1f26358fd`) vide la
  file réseau avant de tester « GAMECREATE » [O]. Les paquets traités dans le même passage que TS_SC_LOGIN_RESULT sont
  donc distribués à la scène avant que le LOGIN_RESULT mis en attente ne crée le joueur local.
- La scène (FUN_00a47720, `ev_dd29c03934134ecd84a05ede2012c0af427bc6b5e8761e774e7a4d54db43f76f`) ignore tout en état
  0xd et met les messages réseau en file en état 9.
- Il n'est pas établi que la fenêtre et le handle local (+0x204) soient prêts quand la rafale est traitée. Cette
  question vaut pour tous les paquets de connexion (`network_protocol.md` §8.7).

## 4. RappelzCore

- `rz-proto` : `CsSetProperty` (508) ; `ScProperty.text` passe en octets, sans conversion par le codepage.
- Stockage dans la table AzerothCore inchangée `character_account_data`, comme les données que le client WoW téléverse
  (CMSG_UPDATE_ACCOUNT_DATA). `data` (blob) garde les octets reçus, `time` la date d'écriture. Les types repris sont ceux
  qu'AzerothCore réserve au personnage :

| Nom | `type` | Type AzerothCore |
|---|---|---|
| `client_info` | 1 | `PER_CHARACTER_CONFIG_CACHE` |
| `current_key` | 3 | `PER_CHARACTER_BINDINGS_CACHE` |
| `saved_key` | 5 | `PER_CHARACTER_MACROS_CACHE` (pas de macros dans Rappelz) |
| `quick_slot` | 6 | `PER_CHARACTER_LAYOUT_CACHE` |

- Écriture immédiate et seulement si la valeur change, comme `WorldSession::SetAccountData`. Les autres noms sont
  refusés et journalisés : 508 ne permet pas de modifier l'or ou le niveau. Une valeur de plus de 16 Kio est refusée
  (borne du serveur ; 96 raccourcis tiennent en environ 4 Kio).
- Connexion : les réglages sont envoyés en dernier, après les créatures et la formation, dans l'ordre des types, donc
  `quick_slot` à la fin (`client_settings.rs`).
- `socket[0]` d'une carte de créature = guid de la carte, qui est aussi `character_pet.id` (`creature_skills.rs`).
  `socket[1..3]` gardent les niveaux de stade (`summon_protocol.md`).

## 5. Essai réel (MariaDB 3310, rz-bot)

Personnage de test Rcore, sans réglage enregistré au départ ; `rz-bot --set-property nom=valeur` (`\xHH` pour un octet).

1. Envoi des quatre réglages, de `gold=999999` et d'un `saved_key` de 17 000 octets :
   - quatre lignes `character_account_data`, types 1, 3, 5 et 6 ;
   - les octets sont identiques à l'envoi, y compris `81 E9` dans `current_key` ;
   - `gold` et le `saved_key` trop long sont refusés et journalisés. L'or ne change pas et le `saved_key` valide reste.
2. Reconnexion :
   - les quatre propriétés reviennent en chaîne, octet pour octet, dans l'ordre `client_info`, `current_key`,
     `saved_key`, `quick_slot` ;
   - chacune arrive après l'inventaire, la liste de compétences et les fiches de créature ;
   - les cartes 2 et 3 portent `socket[0]` = 2 et 3.
3. Renvoi du même `quick_slot` : la colonne `time` ne change pas, donc il n'y a pas de nouvelle écriture.

Les lignes de test sont supprimées et le personnage est restauré après l'essai.

## 6. Limites

- Le déclencheur de l'envoi de `saved_key` et le format des tables de touches ne sont pas suivis.
- La place du bloc `CLIENTVER=2|` dans `quick_slot` est déduite.
- La préparation de la fenêtre au moment où arrive la rafale de connexion n'est pas établie (§3).
- Seuls les lecteurs de `socket[0]` passant par FUN_006e5640 sont connus. Une lecture directe d'objet+0x30 ailleurs,
  par exemple dans une infobulle, n'a pas été recherchée.
- Aucune limite de fréquence au-delà de « seulement si la valeur change » ; c'est aussi le cas d'AzerothCore.
