# Amis et liste noire — client Rappelz NoLimits (SFrame.exe)

Analyse **statique** (Ghidra 12.1.4 via REA) de `Rappelz NoLimits\SFrame.exe`, SHA-256
`27f42fc8f6b08df8c239640b938d601aeaebb7b3db0c89fc47755325a98a410d`. SFrame.exe n'a jamais été exécuté. Conventions de
`summon_protocol.md` : [O] observé dans l'assembleur ou les octets, [D] déduit.

Comme le groupe (`party_protocol.md`) et la guilde (`guild_protocol.md`), le messager **n'a pas de paquet** : tout passe par
le chat, dans les deux sens. Le client garde deux listes : les amis (SFriendMgr) et la liste noire (SCutMgr, « cut »).

## 1. Serveur → client : TS_SC_CHAT (22), expéditeur `@FRIEND`, type 140

- [O] FUN_006cac50 aiguille le **type 140** (0x8c) : il découpe le texte sur `|` et regarde le premier jeton
  (`ev_599baef70a90ca4744a1110e29ce1e8a7c8d67d581799400313133272c43ca17`, même fonction que pour la guilde) :
  - `FLIST` ou `FSTATUS` vont à SFriendMgr (gestionnaire de chat +0x48, emplacement +0x18). Après `FLIST`, l'interface reçoit
    `friend_update`.
  - `DLIST` va à SCutMgr (gestionnaire de chat +0x4c, emplacement +0x18). Ensuite, l'interface reçoit `cut_update`.
- [O] L'affichage du chat FUN_0074bd30 ignore les types 0x50, 0x6e, 0x78, 0x82, **0x8c**, 0x96 et 0xaa. Ces messages ne
  s'affichent donc jamais dans la fenêtre de chat (`ev_980b64e8397ab6133e746a07c31cb7b2f50bafbb024bff18e81da5ef41a42b95`). La
  même fonction range l'expéditeur `@FRIEND` (chaîne 0xd36a00) parmi les expéditeurs système.
- [O] Le découpeur FUN_00a242c0 garde les jetons vides (voir `guild_protocol.md`). FUN_00701310 retire le premier jeton
  (`vector::erase(begin)`) avant de passer les autres au lecteur de liste
  (`ev_81f1ea8c0f44c445904424cf870d2ad7b315d2dce71867a3804e17a747a5c031`).

### SFriendMgr (vtable 0xd32dd8)

- [O] L'emplacement 6, FUN_006f39d0, reconnaît `FLIST` et `FSTATUS`
  (`ev_d7d99893e396af0e4b27ac12bfdb1e6da5795e381e55fb07ec3161aaeb509207`) :
  - **`FLIST|nom|état|nom|état…`** : la commande est retirée, puis l'emplacement 7 FUN_006f9d30 vide la liste et lit les paires.
    Chaque nom crée ou retrouve un membre (structure de 0x70 octets, FUN_006f08d0, la même que pour la guilde), et
    `+0x2c = atoi(état)` (`ev_6ce01ff45f73321fac3f4b45f17674e8a9292e1f50c233d63770a064823cadc1`). `FLIST` seul vide la liste.
  - **`FSTATUS|nom|état`** (2 champs au moins) : met à jour `+0x2c` de l'ami trouvé par nom (emplacement +0x50), puis poste
    `SIMSG_UI_FRIEND_UPDATE`. Un nom absent de la liste est ignoré.
- [D] `+0x2c` est l'indice « en ligne » de la structure membre : 0 = hors ligne, 1 = en ligne. Dans la ligne de guilde
  (FUN_00843930), ce même champ choisit l'icône hors ligne. L'interface des amis (SUICommunityFriend) n'a pas été tracée.

### SCutMgr (RTTI `.?AVSCutMgr@@`, vtable 0xd32e80)

- [O] Vtable trouvée par le descripteur de type 0xeacd04, puis le COL 0xe048f8 référencé en 0xd32e7c
  (`ev_e433d8c95c0d6305ff27f98b3142e89e6f3b1d4c038dfb33d0c5ae21929c5029`,
  `ev_8c85551429edabb083141ac948d678f8e30c2df03bca2da05a5bd2d13ae6a65d`,
  `ev_1bd7a6ec9af2e6f02c02384dcb5dcb3d8c5cb56a0920091a803de888a7d7c920`).
- [O] L'emplacement 6, FUN_006f38d0, ne reconnaît que **`DLIST`**. Il retire la commande et passe les noms à l'emplacement 7
  (`ev_1860120fcd567d56961d65a87a495c0321685d7092f3b5ea0f602c4ed7b64564`).
- [O] L'emplacement 7, FUN_006f9c40, vide la liste puis ajoute un membre par nom : **`DLIST|nom|nom…`**. Si un nom est déjà
  présent (emplacement +0x78), la lecture **s'arrête** et les noms suivants sont perdus. Le serveur ne doit donc jamais envoyer
  de doublon (`ev_81a2c264b653488077ac765b08acf7546bc86b439b4f24ef8c03a8cb13046426`).

Aucun code d'erreur ni accusé de réception n'existe côté client pour les amis. Les refus du serveur passent donc par un
message `@NOTICE`.

## 2. Client → serveur : TS_CS_CHAT_REQUEST (20), type 0

- [O] FUN_006d2e60, cas 0x66 (boîte de confirmation du messager) : selon le sous-type 1 à 4, le client formate
  `/add_friend %s`, `/del_friend %s`, `/add_denial %s` ou `/del_denial %s` (chaînes 0xd317e4, 0xd317f4, 0xd31804, 0xd31814).
  Il envoie ensuite le texte par FUN_006d77a0(0, 0, texte), donc en chat de type 0
  (`ev_faee21abbe59531bd0e216ad76845aed4c3ff8b0813faaa6291c0a0ad8126090`,
  `ev_51d1c83e5966113a839169995898f68956a8b06d725e65ad4b01775087c183a8`).
- [O] Les actions de menu `add_friend` et `block_friend` (FUN_008d26f0) cherchent d'abord le nom dans la liste concernée
  (emplacement +0x78). Elles ouvrent ensuite la boîte « ajouter » (1 ou 3) si le nom est absent, ou « retirer » (2 ou 4) s'il
  est présent.

## 3. RappelzCore

| Pièce | Rôle |
|---|---|
| `shared/rz-proto/src/friend_text.rs` | constantes `@FRIEND` / 140, textes `FLIST`, `FSTATUS`, `DLIST`, lecture des quatre commandes |
| `shared/rz-database/src/social.rs` | table AzerothCore inchangée `character_social` |
| `RappelzCore/worldserver/src/friend.rs` | listes en mémoire, règles, messages, écriture en base, commande `.friend` |

Règles, alignées sur `PlayerSocial` / `SocialMgr` d'AzerothCore :

- Une ligne de `character_social` par couple (`guid`, `friend`), avec le masque `flags` : 1 = ami, 2 = ignoré. Les deux
  drapeaux sont indépendants. La ligne est supprimée quand le masque retombe à 0. `note` reste vide.
- 50 amis et 50 ignorés au plus (`SOCIALMGR_FRIEND_LIMIT`, `SOCIALMGR_IGNORE_LIMIT`). Le joueur ne peut pas s'ajouter
  lui-même, et un doublon est refusé.
- Un personnage hors ligne peut être ajouté. Le nom est cherché parmi les joueurs en ligne (casse ignorée), puis en base : tel
  quel, puis normalisé comme `normalizePlayerName` (majuscule initiale).
- Entrée en jeu : le joueur reçoit `FLIST` (état 1 pour les amis en ligne) et `DLIST`, même vides, pour remplacer toute liste
  restée dans le client. Ceux qui l'ont en ami reçoivent `FSTATUS|nom|1`, et `FSTATUS|nom|0` à sa sortie.
- Après chaque ajout ou retrait, la liste concernée est renvoyée en entier : le client n'a pas de commande d'ajout unitaire.
- Un joueur ignoré ne peut plus chuchoter à celui qui l'ignore. Il reçoit « X ne souhaite pas recevoir vos messages. »
- Personnage supprimé : ses lignes partent (`guid` ou `friend`), comme dans `Player::DeleteFromDB`. Les joueurs en ligne
  concernés reçoivent leurs listes à jour.
- `.friend add|del|ignore|unignore <nom>` et `.friend list` font la même chose depuis le chat.

## 4. Essai réel (MariaDB 3310, rz-bot)

Comptes de test rtest/Rcore et rtest2/Rtwo. rz-bot journalise les textes `@FRIEND` (`[amis]`) et sait chuchoter
(`--whisper Nom:texte`).

1. Rtwo envoie `/add_denial Rcore` et reçoit `DLIST|Rcore`. Rcore envoie `/add_friend Rtwo` et reçoit `FLIST|Rtwo|1`. Les
   essais suivants sont refusés :
   - `/add_friend rtwo` : « déjà dans vos amis » ;
   - `/add_friend Inconnu` : « Personnage introuvable » ;
   - `/add_friend Rcore` : « vous ajouter à vos amis ».

   Le chuchotement de Rcore à Rtwo est refusé (« Rtwo ne souhaite pas recevoir vos messages »). En base : `1>2 flags=1`,
   `2>1 flags=2`.
2. Rcore se connecte pendant que Rtwo est hors ligne et reçoit `FLIST|Rtwo|0`. Rtwo arrive : Rcore reçoit `FSTATUS|Rtwo|1`.
   Rtwo retire Rcore de sa liste noire et reçoit `DLIST`.
3. Rcore chuchote « coucou » : Rtwo le reçoit. Rcore met Rtwo en liste noire et reçoit `DLIST|Rtwo`. Quand Rtwo part, Rcore
   reçoit `FSTATUS|Rtwo|0`. En base : `1>2 flags=3`.
4. Après redémarrage du serveur, la relation est rechargée et Rcore reçoit `FLIST|Rtwo|0` et `DLIST|Rtwo`. `/del_friend RTWO`
   et `/del_denial Rtwo` vident les listes ; le second `/del_denial` est refusé. La table est vide.

Non vérifié : le client graphique original, et l'affichage de l'état dans la fenêtre des amis (voir la déduction sur `+0x2c`).
