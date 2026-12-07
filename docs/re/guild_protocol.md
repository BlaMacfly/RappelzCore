# Guildes — client Rappelz NoLimits (SFrame.exe)

Analyse **statique** (Ghidra 12.1.4 via REA) de `Rappelz NoLimits\SFrame.exe`, SHA-256
`27f42fc8f6b08df8c239640b938d601aeaebb7b3db0c89fc47755325a98a410d`. SFrame.exe n'a jamais été exécuté. Conventions de
`summon_protocol.md` : [O] observé dans l'assembleur ou les octets, [D] déduit. Un sous-agent a fait un premier relevé ; les points
repris ici ont été relus sur le binaire et portent leur Evidence ID.

Comme le groupe (`party_protocol.md`), la guilde **n'a pas de paquet** : tout passe par le chat, dans les deux sens.

## 1. Serveur → client : TS_SC_CHAT (22), expéditeur `@GUILD`, type 110

- [O] Le préfiltre FUN_00a26e60 reconnaît l'expéditeur **`@GUILD`** (chaîne 0xd369e0) et journalise le message. Il garde le type
  du paquet tel quel (`ev_d1671ba41d2cb289e7def4c37791c520839cb1fac8a8182eabe3a6b6dca5570e`).
- [O] Il consomme lui-même `GDONATE|…`, un ajout de NoLimits, et laisse passer `GUPGRADE|…` après mise en cache. Il laisse passer
  `GINFO`, `GMEMBER` et `MEMO` sans les toucher. Le texte est ensuite reposté en message interne.
- [O] FUN_006cac50 aiguille le **type 110** (`cmp eax, 0x6e` à 0x6cadb3) vers SGuildMgr (vtable 0xd32d1c, emplacement +0xa4 =
  FUN_006f40c0) (`ev_599baef70a90ca4744a1110e29ce1e8a7c8d67d581799400313133272c43ca17`). Le serveur envoie donc `@GUILD` avec le
  type 110 dans le paquet.
- [O] Découpage sur `|`. FUN_00a1bb40 pousse le jeton courant à **chaque** séparateur, vide ou non : un champ vide compte
  (`ev_7e116f4aa54d5c376f071bfbc3fc23e27525847a6fd46900bef70a38326010a5`). Selon un drapeau de l'appelant, `\` et `"` peuvent être
  traités à part : RappelzCore les retire des textes envoyés.
- Les nombres sont lus avec atoi et les handles avec strtoul en base 10. L'identifiant de guilde et la clé restent des i32 positifs.

Le même texte est affiché par FUN_008d0120 (texte de String.dbc selon la commande, voir la colonne « Affichage »).

| Commande | Champs (après la commande) | Effet côté client | Affichage |
|---|---|---|---|
| `CREATE` | guilde | le joueur devient chef et s'ajoute à la liste (FUN_006f6a40) | ouvre la fenêtre de guilde |
| `GINFO` | id, guilde, chef, f4, annonce, f6, f7, url (9 jetons au moins) | état de la guilde ; marque « dans une guilde » | — |
| `GMEMBER` / `MINFO` | handle, nom, niveau, métier, classe, f6, f7, f8, f9, en ligne (11 jetons) | ajout ou mise à jour d'un membre | — |
| `INVITE` | inviteur, guilde, id, clé | boîte d'invitation | 0x774 |
| `JOIN` | guilde | le joueur rejoint la guilde | 0x25d |
| `NEW` | membre | ajout d'un membre | 0x25e |
| `LEAVE` | membre | retrait ; le client qui se reconnaît vide sa guilde | 0x265 / 0x266 |
| `KICK` | guilde, membre | idem, membre lu au 3e jeton | 0x261 / 0x262 |
| `PROMOTE` | guilde, nouveau chef | change le chef | 0x26a |
| `DESTROY` | guilde | vide la guilde | 0x271 |
| `LOGIN` / `LOGOUT` | guilde, membre / membre | membre en ligne / hors ligne | 0x26f / 0x270 |
| `CHANGE_LEVEL` / `CHANGE_JOB` | membre, valeur | niveau (+0x24), métier (+0x20) | — |
| `NOTICE` | texte | nouvelle annonce | — |

Erreurs affichées : `ERROR_ALREADY_GUILD_MEMBER`, `ERROR_TARGET_ANOTHER` et `ERROR_YOU_CAN_JOIN_ONLY_ONE_GUILD` (0x26d),
`INVLIAD_GUILD_NAME` (0x1b0, orthographe du client), `ALREADY_EXIST` (0x1af), `ERROR_MAX` (0x6f), `ERROR_INVALID_GUILD` (0x275),
`ERROR_GUILD_REJOIN_LIMIT` et `ERROR_GUILD_BLOCK_TIME_LIMIT` (0x278). `ERROR_PERMISSION` et `ERROR_NOT_EXIST` sont lus par
SGuildMgr.

Non analysés : alliances (`AINFO`, `/gacreate`…), permissions (`GPERMISSION`, `CHANGE_PERMISSION*`), `LIST`, `MEMO`, `URL`, raid de
guilde, `GDONATE` / `GUPGRADE`, icônes (`GICON`, `GCHANGE`), paquets 650 TM_SC_SHOW_CREATE_GUILD et 651 TM_SC_OPEN_GUILD_WINDOW.

### Liste des membres

- [O] FUN_006f28b0 (GMEMBER) lit les jetons 1 à 10 dans une table d'indices (octets 0xe937c8 = `01…0a`,
  `ev_5432fd8501c5f62a34a3bca9149da83499e22ffc719f7a7fc3b3af690267cb47`). Il crée le membre s'il n'existe pas, sinon il le met à jour
  (`ev_b4359254d03a1af298b1e8a6bdceea6fed3ea22b81f08f7b9a6aa924e9b6e457`).
- Champs du membre : handle +4, nom +8, métier +0x20, niveau +0x24, classe +0x34, f6 à f9 de +0x58 à +0x64, en ligne +0x2c.
- Le chef est reconnu par comparaison avec le nom du chef de GINFO : il faut envoyer GINFO avant les GMEMBER.
- [O] Affichage de la liste (FUN_00843930) : la classe 7 est le chef de guilde, les classes 1 à 6 prennent le nom des six groupes de
  permissions. Le dernier champ vaut 0 (hors ligne) ou 1 (en ligne).
- [O] Le retrait d'un membre (FUN_006f6c40, appelé par LEAVE et KICK) vide toute la guilde quand le nom est celui du joueur
  (`ev_e6b8c9e2870b3f5b6a11ed8a5eb45eff21dac4e1e32ea4b1460894cd41786321`). Le partant reçoit donc le même LEAVE ou KICK que les
  autres. C'est l'inverse du groupe, où le serveur doit envoyer DESTROY.

## 2. Client → serveur : TS_CS_CHAT_REQUEST (20), type 0

Commandes relevées dans les chaînes (`ev_b866c24001f22bdbf10f41b59a560abf7585f94a0163c451f64137c3e3ff6051`) et dans leurs constructeurs :

- Création (FUN_008d26f0) : `/gcreate  <nom>`, avec **deux** espaces ; le client remplace `'` par `` ` ``.
- Fenêtre de guilde (FUN_006d2e60) : `/ginvite <joueur>`, `/gpromote <joueur>`, `/gdestroy`, `/gnotice <texte>`, plus `/gurl`,
  `/gmemo` et `/gpermission*`, non traités.
- Réponse à INVITE (FUN_007980c0) : accepter envoie `/gjoin <id> <clé>`, refuser envoie `/gjoin <id>`.
- Boîtes de confirmation (FUN_00797f10) : `/guild_kick <joueur>`, `/guild_leave`, `/guild_disband`.
- [D] `/gicon <id>` : le client le demande pour une guilde dont il n'a pas l'icône. Le serveur l'ignore, il n'a pas d'icônes.

## 3. RappelzCore

- **Protocole** : `rz_proto::guild_text` construit les messages du §1 et reconnaît les commandes du §2 (`Command::parse`).
- **Guildes** : `worldserver/src/guild.rs`. Une guilde est attachée aux personnages (guid) et survit à la déconnexion, comme dans
  AzerothCore. Le bloc ENTER (`guild_id`) et TS_SC_LOGIN_RESULT portent l'identifiant de guilde.
- **Base** : tables AzerothCore inchangées, via `rz_database::guilds` :
  - `guild` : `leaderguid` = chef, `motd` = annonce, `createdate` ;
  - `guild_member` : `rank` 0 = chef (classe 7), 1 à 6 = classes 6 à 1 ;
  - `guild_rank` : 7 rangs créés avec la guilde. Droits du chef : `GR_RIGHT_ALL` (0x00DDFFBF). Droits des autres rangs : écouter et
    parler sur le canal de guilde (3).
  - La dissolution vide aussi `guild_eventlog`. Le journal n'est pas encore rempli.
- **Règles du serveur [D], le client n'en donne aucune** :
  - nom de 1 à 24 caractères (colonne `guild.name`), unique sans tenir compte de la casse, sans `|`, `"` ni `\` ;
  - 100 membres au plus (`ERROR_MAX`) ;
  - le chef seul invite, exclut, passe la main, pose l'annonce et dissout ; sinon `ERROR_PERMISSION` ;
  - invitation valable 60 s, avec une clé aléatoire vérifiée par `/gjoin` ;
  - nouveau membre au rang le plus bas (6, classe 1). À la passation, l'ancien chef devient officier (rang 1), comme dans
    AzerothCore ;
  - comme dans AzerothCore, le chef ne peut pas quitter sa guilde : il passe la main ou la dissout ;
  - un personnage supprimé quitte sa guilde. S'il en était le chef, le membre de meilleur rang le remplace ; la guilde disparaît
    avec son dernier membre ;
  - annonce de 128 caractères au plus (colonne `motd`) ;
  - le canal de guilde (TS_CS_CHAT_REQUEST de type 11) est relayé aux membres en ligne.
- **Erreurs** : en plus d'un message @NOTICE en français, le serveur envoie le code reconnu par le client : `ALREADY_EXIST`,
  `INVLIAD_GUILD_NAME`, `ERROR_MAX`, `ERROR_ALREADY_GUILD_MEMBER`, `ERROR_TARGET_ANOTHER`, `ERROR_INVALID_GUILD` ou `ERROR_PERMISSION`.
- **Messages envoyés** :

| Événement | Destinataires et messages |
|---|---|
| création | au chef : `CREATE`, `GINFO`, `GMEMBER` |
| invitation | à l'invité : `INVITE` |
| acceptation | au nouveau membre : `JOIN`, `GINFO`, un `GMEMBER` par membre ; aux autres : `NEW`, `GMEMBER` |
| départ ou exclusion | au partant et aux autres : `LEAVE` ou `KICK` |
| passation | à tous : `PROMOTE`, puis `GMEMBER` du nouveau et de l'ancien chef |
| dissolution | à tous : `DESTROY` |
| annonce | à tous : `NOTICE` |
| connexion d'un membre | à lui : `GINFO`, un `GMEMBER` par membre ; aux autres : `LOGIN`, `GMEMBER` |
| déconnexion d'un membre | aux autres : `LOGOUT`, `GMEMBER` (handle 0, hors ligne) |
| montée de niveau | à tous : `CHANGE_LEVEL` |

- **Commande `.guild`** : create, invite, accept, decline, leave, kick, leader, notice, disband. Elle passe par les mêmes actions.
- Les autres joueurs voient le nouvel identifiant de guilde d'un personnage à leur prochaine rencontre avec lui (bloc ENTER).

## 4. Essai réel (MariaDB 3310, rz-bot)

Rcore (niveau 20) et Rtwo (niveau 1) ; rz-bot accepte l'invitation comme la boîte du client (`--guild-accept`).

1. Rcore envoie `/gcreate  Les Fiers` et reçoit `CREATE`, `GINFO|1|Les Fiers|Rcore|0||0|0|` et `GMEMBER` en classe 7. Un second
   `/gcreate` donne `ERROR_ALREADY_GUILD_MEMBER`.
2. Rcore envoie `/ginvite Rtwo`. Rtwo reçoit `INVITE|Rcore|Les Fiers|1|<clé>` et répond `/gjoin 1 <clé>`. Rtwo reçoit `JOIN`, `GINFO`
   et deux `GMEMBER` ; Rcore reçoit `NEW|Rtwo` et le `GMEMBER` de Rtwo en classe 1.
3. Rcore se déconnecte : Rtwo reçoit `LOGOUT|Rcore` et un `GMEMBER` hors ligne.
4. Rcore revient : il reçoit l'état complet, Rtwo reçoit `LOGIN`. Rcore enchaîne :
   - `/gnotice …` : `NOTICE` reçu par les deux ;
   - `/guild_leave` : refusé par `ERROR_PERMISSION` ;
   - `/gpromote Rtwo` : `PROMOTE`, Rtwo passe en classe 7, Rcore en classe 6 ;
   - `/guild_leave` : `LEAVE|Rcore` reçu par les deux.
5. Base après l'étape 4 : `guild` (1, chef 2, annonce enregistrée, date de création), une ligne `guild_member` (Rtwo, rang 0) et
   7 lignes `guild_rank`.
6. Rcore est remis dans la guilde en base, puis le serveur redémarre et recharge la guilde. Rtwo, seul en ligne, reçoit
   `GINFO|1|Les Fiers|Rtwo|0|Bienvenue chez les Fiers|0|0|`, où Rcore a le handle 0. `/guild_kick Rcore` donne `KICK`,
   `/guild_disband` donne `DESTROY`, et les trois tables se vident.

Non vérifié : le client graphique d'origine n'a pas été essayé, et le canal de guilde (type 11) n'a pas été essayé en réel.
