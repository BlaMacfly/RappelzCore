//! rz-bot : client Rappelz sans interface, pour tester RappelzCore de bout en bout.
//!
//! `rz-bot --account test --password test --character Bot1 [--say "bonjour"] [--stay 10]`
//! Parcours : TS_CA_VERSION → RSA/AES → TS_CA_ACCOUNT → liste et choix du royaume →
//! worldserver → liste/création du personnage → TS_CS_LOGIN → déplacement → chat → sortie.

use std::time::Duration;

use anyhow::{bail, Context, Result};
use clap::Parser;
use rz_proto::conn::{self, PacketReader};
use rz_proto::msg::{self, id, EnterKind, Message, MovePoint};
use rz_proto::secure::ClientKeyPair;
use tokio::net::TcpStream;

#[derive(Parser)]
struct Cli {
    #[arg(long, default_value = "127.0.0.1")]
    host: String,
    #[arg(long, default_value_t = 4615)]
    port: u16,
    #[arg(long)]
    account: String,
    #[arg(long)]
    password: String,
    #[arg(long)]
    character: String,
    /// Race Rappelz : 3 Gaia, 4 Deva, 5 Asura.
    #[arg(long, default_value_t = 4)]
    race: i32,
    #[arg(long)]
    say: Option<String>,
    /// Secondes passées dans le monde (réception des ENTER/MOVE/CHAT des autres).
    #[arg(long, default_value_t = 3)]
    stay: u64,
    /// Commandes de chat envoyées après l'entrée en jeu (ex. « .additem 244201 »).
    #[arg(long = "cmd")]
    cmds: Vec<String>,
    /// Chuchotements « Nom:texte » envoyés après les commandes (chat de type 3).
    #[arg(long = "whisper")]
    whispers: Vec<String>,
    /// Attaque le premier monstre visible.
    #[arg(long)]
    attack: bool,
    /// Équipe le premier objet du sac à l'emplacement donné.
    #[arg(long)]
    equip: Option<u8>,
    /// Parle au PNJ le plus proche et ouvre sa boutique.
    #[arg(long)]
    talk: bool,
    /// Avec --talk : ouvre cette quête chez le PNJ, l'accepte ou la rend (comme la fenêtre de récompense).
    #[arg(long)]
    quest: Option<i32>,
    /// Avec --talk : ouvre l'entrepôt du PNJ, y dépose le premier objet du sac et 100 rupees.
    #[arg(long)]
    storage: bool,
    /// Avec --talk : chez un éleveur, menu d'évolution, première créature proposée, confirmation.
    #[arg(long)]
    evolve: bool,
    /// Propose un échange au joueur nommé (premier objet du sac + 50 rupees), jusqu'à la validation.
    #[arg(long)]
    trade_with: Option<String>,
    /// Lance cette compétence (niveau 1) sur le premier monstre visible, jusqu'à sa mort.
    #[arg(long)]
    cast: Option<u16>,
    /// Avec --cast : vise son propre personnage (bonus, soins). Avec --summon : une fois sa créature
    /// apparue (zone qui doit l'atteindre).
    #[arg(long)]
    cast_self: bool,
    /// Avec --cast : ne vise que les monstres de cet id (Monster.dbc).
    #[arg(long)]
    cast_on: Option<u32>,
    /// Avec --cast et --summon : vise sa propre créature dès son apparition (soins, bénédictions).
    #[arg(long)]
    cast_creature: bool,
    /// Avec --cast : après le FIRE (apprivoisement), attaque la cible jusqu'à sa mort.
    #[arg(long)]
    then_attack: bool,
    /// Mort : envoie TS_CS_RESURRECTION de ce type (0 point de retour, 2 objet) 6 s après.
    #[arg(long)]
    resurrect: Option<u8>,
    /// Utilise l'objet du sac portant ce code (une fois, ou --again secondes plus tard une seconde fois).
    #[arg(long)]
    use_item: Option<i32>,
    /// Avec --summon : la créature attaque le premier monstre visible (handle de la créature).
    #[arg(long)]
    summon_attack: bool,
    /// Avec --cast : redemande la compétence une fois, ce nombre de secondes après son tir (bascules).
    #[arg(long)]
    again: Option<u64>,
    /// Avec --summon ou --cast : bouge pendant l'incantation (elle doit être annulée).
    #[arg(long)]
    interrupt: bool,
    /// Coupe brutalement la connexion juste après avoir validé l'échange (test de robustesse).
    #[arg(long)]
    vanish: bool,
    /// Accepte la première demande d'échange reçue et valide.
    #[arg(long)]
    trade_accept: bool,
    /// Ramasse les objets au sol visibles (TS_CS_TAKE_ITEM).
    #[arg(long)]
    loot: bool,
    /// Invoque la créature de la première carte reçue (TS_CS_SKILL 4001, formation place 1).
    #[arg(long)]
    summon: bool,
    /// Avec --summon : invoque la carte portant cette créature plutôt que la première.
    #[arg(long)]
    summon_code: Option<i32>,
    /// Avec --summon : utilise « Change-Nom de Créature » (920004 ou 950079) quand la créature apparaît,
    /// puis répond à la saisie (322) avec ce nom (323).
    #[arg(long)]
    rename: Option<String>,
    /// Renvoie la créature dès qu'elle apparaît (TS_CS_SKILL 4002).
    #[arg(long)]
    unsummon: bool,
    /// Avec --summon : monte la créature dès qu'elle apparaît (`/mount_creature`, comme le bouton du
    /// client), puis se déplace une fois monté. Descendre : `--late /unmount_creature`.
    #[arg(long)]
    mount: bool,
    /// Fait apprendre ces compétences à la créature choisie (--summon-code, sinon la première) avec ses
    /// JP : TS_CS_LEARN_SKILL (402) avec son handle, au niveau suivant, une requête après l'autre.
    #[arg(long = "creature-learn")]
    creature_learn: Vec<i32>,
    /// Demande la liste du dos de la carte choisie (TS_CS_SUMMON_CARD_SKILL_LIST 452 → 451).
    #[arg(long)]
    card_skills: bool,
    /// Avec --summon : la créature lance cette compétence (TS_CS_SKILL avec son handle, au niveau
    /// appris) sur le premier monstre visible, puis une seconde fois juste après le FIRE (recharge).
    #[arg(long)]
    creature_cast: Option<u16>,
    /// Avec --creature-cast : la créature se vise elle-même dès son apparition, comme le client pour
    /// une compétence sans cible à choisir (création d'objets 9001).
    #[arg(long)]
    creature_self: bool,
    /// Avec --creature-cast : la créature vise son maître dès son apparition (soins, bénédictions).
    #[arg(long)]
    creature_on_master: bool,
    /// Jette au sol le premier objet du sac (TS_CS_DROP_ITEM).
    #[arg(long)]
    drop: bool,
    /// Répond à une invitation de groupe (INVITE) par `/pjoin id clé`, comme la boîte du client.
    #[arg(long)]
    party_accept: bool,
    /// Répond à une invitation de guilde (INVITE) par `/gjoin id clé`, comme la boîte du client.
    #[arg(long)]
    guild_accept: bool,
    /// Réglage du client « nom=valeur » envoyé après l'entrée en jeu (TS_CS_SET_PROPERTY 508), comme la
    /// fenêtre des raccourcis ; `\xHH` insère un octet. Les réglages reçus à la connexion sont journalisés.
    #[arg(long = "set-property")]
    set_properties: Vec<String>,
    /// Commandes de chat envoyées --late-delay secondes après l'entrée en jeu.
    #[arg(long = "late-cmd")]
    late_cmds: Vec<String>,
    #[arg(long, default_value_t = 4)]
    late_delay: u64,
}

/// Valeur de `--set-property` : texte, `\xHH` pour un octet, `\\` pour la barre oblique inverse.
fn unescape(s: &str) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut rest = s.as_bytes();
    while let Some((&c, tail)) = rest.split_first() {
        rest = tail;
        if c != b'\\' {
            out.push(c);
        } else if rest.first() == Some(&b'\\') {
            out.push(b'\\');
            rest = &rest[1..];
        } else {
            let hex = rest.get(1..3).filter(|_| rest.first() == Some(&b'x')).context("--set-property : \\xHH attendu")?;
            out.push(u8::from_str_radix(std::str::from_utf8(hex)?, 16)?);
            rest = &rest[3..];
        }
    }
    Ok(out)
}

/// Octets lisibles dans le journal : ASCII imprimable tel quel, le reste en `\xHH`, 160 octets au plus.
fn escape(b: &[u8]) -> String {
    let shown: String =
        b.iter().take(160).map(|&c| if (0x20..0x7f).contains(&c) && c != b'\\' { (c as char).to_string() } else { format!("\\x{c:02x}") }).collect();
    if b.len() > 160 { format!("{shown}…") } else { shown }
}

async fn expect(r: &mut PacketReader, wanted: u16) -> Result<rz_proto::RawPacket> {
    let fut = async {
        loop {
            let p = r.recv().await?.context("connexion fermée")?;
            if p.id == wanted {
                return Ok::<_, anyhow::Error>(p);
            }
            tracing::debug!("paquet {} ignoré en attendant {wanted}", p.id);
        }
    };
    tokio::time::timeout(Duration::from_secs(10), fut)
        .await
        .with_context(|| format!("délai dépassé en attendant {wanted}"))?
}

#[tokio::main]
async fn main() -> Result<()> {
    rz_common::init_logging("info");
    let cli = Cli::parse();
    let key = rz_proto::cipher::DEFAULT_KEY;

    // ── Authserver
    let (mut r, mut w) = conn::split(
        TcpStream::connect((cli.host.as_str(), cli.port)).await?,
        key,
    );
    w.send(&msg::CaVersion(msg::Version {
        version: msg::CLIENT_VERSION.into(),
    }))
    .await?;
    let keys = ClientKeyPair::generate()?;
    w.send(&msg::CaRsaPublicKey {
        pem: keys.public_pem(),
    })
    .await?;
    let aes = keys
        .open(&msg::AcAesKeyIv::from_packet(&expect(&mut r, id::TS_AC_AES_KEY_IV).await?)?.data)?;
    let mut pwd = cli.password.clone().into_bytes();
    pwd.push(0);
    w.send(&msg::CaAccount {
        account: cli.account.clone(),
        password: aes.encrypt(&pwd),
    })
    .await?;
    let res = msg::AcResult::from_packet(&expect(&mut r, id::TS_AC_RESULT).await?)?;
    if res.result != 0 {
        bail!("authentification refusée (code {})", res.result);
    }
    tracing::info!("[auth] compte {} accepté", cli.account);
    w.send(&msg::CaServerList).await?;
    let list = msg::AcServerList::from_packet(&expect(&mut r, id::TS_AC_SERVER_LIST).await?)?;
    let server = list.servers.first().context("aucun royaume")?.clone();
    tracing::info!(
        "[auth] {} royaume(s) ; choix de « {} » ({}:{})",
        list.servers.len(),
        server.name,
        server.ip,
        server.port
    );
    w.send(&msg::CaSelectServer {
        server_idx: server.index,
    })
    .await?;
    let sel = msg::AcSelectServer::from_packet(&expect(&mut r, id::TS_AC_SELECT_SERVER).await?)?;
    let key_bytes = aes.decrypt(&sel.encrypted_key)?;
    let otk = u64::from_le_bytes(key_bytes[..8].try_into()?);
    tracing::info!("[auth] clé one-time reçue");
    drop((r, w));

    // ── Worldserver : lobby
    let (mut r, mut w) = conn::split(
        TcpStream::connect((server.ip.as_str(), server.port as u16)).await?,
        key,
    );
    w.send(&msg::CsVersion(msg::Version {
        version: msg::CLIENT_VERSION.into(),
    }))
    .await?;
    w.send(&msg::CsAccountWithAuth {
        account: cli.account.clone(),
        one_time_key: otk,
    })
    .await?;
    let res = msg::ScResult::from_packet(&expect(&mut r, id::TS_SC_RESULT).await?)?;
    if res.result != 0 {
        bail!("worldserver : session refusée (code {})", res.result);
    }
    w.send(&msg::CsCharacterList {
        account: cli.account.clone(),
    })
    .await?;
    let mut chars =
        msg::ScCharacterList::from_packet(&expect(&mut r, id::TS_SC_CHARACTER_LIST).await?)?
            .characters;
    tracing::info!(
        "[lobby] {} personnage(s) : {:?}",
        chars.len(),
        chars.iter().map(|c| &c.name).collect::<Vec<_>>()
    );
    if !chars.iter().any(|c| c.name == cli.character) {
        w.send(&msg::CsCheckCharacterName {
            name: cli.character.clone(),
        })
        .await?;
        let chk = msg::ScResult::from_packet(&expect(&mut r, id::TS_SC_RESULT).await?)?;
        tracing::info!("[lobby] vérification du nom : code {}", chk.result);
        let info = msg::LobbyCharacterInfo {
            sex: 2,
            race: cli.race,
            level: 1,
            job: 0,
            name: cli.character.clone(),
            ..Default::default()
        };
        w.send(&msg::CsCreateCharacter { info }).await?;
        let created = msg::ScResult::from_packet(&expect(&mut r, id::TS_SC_RESULT).await?)?;
        if created.result != 0 {
            bail!("création refusée (code {})", created.result);
        }
        w.send(&msg::CsCharacterList {
            account: cli.account.clone(),
        })
        .await?;
        chars =
            msg::ScCharacterList::from_packet(&expect(&mut r, id::TS_SC_CHARACTER_LIST).await?)?
                .characters;
        tracing::info!(
            "[lobby] personnage {} créé ; liste : {:?}",
            cli.character,
            chars.iter().map(|c| &c.name).collect::<Vec<_>>()
        );
    }

    // ── Monde
    w.send(&msg::CsLogin {
        name: cli.character.clone(),
    })
    .await?;
    let lr = msg::ScLoginResult::from_packet(&expect(&mut r, id::TS_SC_LOGIN_RESULT).await?)?;
    if lr.result != 0 {
        bail!("entrée en jeu refusée (code {})", lr.result);
    }
    tracing::info!(
        "[monde] {} en jeu : handle {}, position ({:.0}, {:.0}), race {}",
        lr.name,
        lr.handle,
        lr.x,
        lr.y,
        lr.race
    );
    // Une incantation exige d'être immobile.
    if cli.cast.is_none() && !cli.summon {
        let target = MovePoint { x: lr.x + 40.0, y: lr.y + 30.0 };
        let points = vec![target];
        w.send(&msg::CsMoveRequest { handle: lr.handle, x: lr.x, y: lr.y, cur_time: 0, speed_sync: false, points }).await?;
    }
    for c in &cli.cmds {
        w.send(&msg::CsChatRequest {
            target: String::new(),
            request_id: 0,
            chat_type: 0,
            message: c.clone(),
        })
        .await?;
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    for wh in &cli.whispers {
        let (target, text) = wh.split_once(':').context("--whisper attend Nom:texte")?;
        w.send(&msg::CsChatRequest { target: target.into(), request_id: 0, chat_type: 3, message: text.into() }).await?;
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    for sp in &cli.set_properties {
        let (name, value) = sp.split_once('=').context("--set-property attend nom=valeur")?;
        let value = unescape(value)?;
        tracing::info!("[réglage] envoi {name} ({} octets) : {}", value.len(), escape(&value));
        w.send(&msg::CsSetProperty { name: name.into(), value }).await?;
    }
    if let Some(say) = &cli.say {
        w.send(&msg::CsChatRequest {
            target: String::new(),
            request_id: 0,
            chat_type: msg::chat_type::NORMAL,
            message: say.clone(),
        })
        .await?;
    }
    w.send(&msg::CsChatRequest {
        target: String::new(),
        request_id: 0,
        chat_type: 0,
        message: ".gps".into(),
    })
    .await?;

    use rz_proto::msg_game::{self as game, id as gid};
    let (mut npcs, mut players, mut moves, mut chats) = (0, Vec::new(), 0, Vec::new());
    let (mut bag, mut attacked, mut hits, mut talked) = (Vec::<u32>::new(), false, 0, false);
    let mut nearest_npc: Option<(u32, f32)> = None;
    // Avec --quest : PNJ à portée encore à essayer.
    let mut npc_queue: std::collections::VecDeque<u32> = Default::default();
    let mut cast_target = None::<u32>;
    let mut again = cli.again;
    let mut first_monster = None::<u32>;
    let mut used = false;
    // Invocations : handle de créature → handle de carte.
    let mut card_of = std::collections::HashMap::<u32, u32>::new();
    // Déjà reçus quand arrivent les réglages : inventaire (207), compétences, fiche de créature (301).
    let mut login_seen = (false, false, false);
    // Objets du sac par code (pour --rename).
    let mut bag_by_code = std::collections::HashMap::<i64, u32>::new();
    let mut rename_asked = false;
    let mut mount_asked = false;
    // Compétences de créature : niveaux connus (créature → compétence → niveau), file d'apprentissage.
    let mut creature_levels = std::collections::HashMap::<u32, std::collections::HashMap<i32, u8>>::new();
    let mut learn_queue: std::collections::VecDeque<i32> = cli.creature_learn.iter().copied().collect();
    let mut learner = None::<u32>;
    // Lancement par la créature : handle de notre créature invoquée, demandes envoyées.
    let (mut my_summon, mut creature_casts) = (None::<u32>, 0u8);
    let mut summoning = false;
    let skill = |skill_id: u16, caster: u32, target: u32| game::CsSkill { skill_id, caster, target, x: 0.0, y: 0.0, z: 0.0, layer: 0, skill_level: 1 };
    // Échange : partenaire, verrous et confirmations vus.
    let (mut trade_partner, mut requested) = (None::<u32>, false);
    let (mut frozen, mut confirmed, mut processed) = (std::collections::HashSet::<u32>::new(), std::collections::HashSet::<u32>::new(), false);
    if let (Some(id), true, false) = (cli.cast, cli.cast_self, cli.summon) {
        cast_target = Some(lr.handle);
        w.send(&skill(id, lr.handle, lr.handle)).await?;
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(cli.stay);
    let late_at = tokio::time::Instant::now() + Duration::from_secs(cli.late_delay);
    let mut late = cli.late_cmds.clone();
    while let Ok(Ok(Some(p))) = tokio::time::timeout_at(deadline, r.recv()).await {
        if !late.is_empty() && tokio::time::Instant::now() >= late_at {
            for c in std::mem::take(&mut late) {
                tracing::info!("[chat] envoi : {c}");
                w.send(&msg::CsChatRequest { target: String::new(), request_id: 0, chat_type: 0, message: c }).await?;
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
        }
        match p.id {
            id::TS_SC_ENTER => match {
                let e = msg::ScEnter::from_packet(&p)?;
                let d = ((e.x - lr.x).powi(2) + (e.y - lr.y).powi(2)).sqrt();
                if matches!(e.kind, EnterKind::Npc { .. })
                    && nearest_npc.is_none_or(|(_, nd)| d < nd)
                {
                    nearest_npc = Some((e.handle, d));
                }
                if cli.talk && cli.quest.is_some() && talked && matches!(e.kind, EnterKind::Npc { .. }) && d < 200.0 {
                    npc_queue.push_back(e.handle);
                }
                if cli.talk && !talked && matches!(e.kind, EnterKind::Npc { .. }) && d < 200.0 {
                    talked = true;
                    w.send(&game::Handle::<{ gid::TS_CS_CONTACT }>(e.handle))
                        .await?;
                }
                if cli.attack && !attacked && matches!(e.kind, EnterKind::Monster { .. }) {
                    attacked = true;
                    tracing::info!("[combat] attaque du monstre {} à {:.0} unités", e.handle, d);
                    // Comme le client : s'approcher de la cible avant de frapper.
                    let t = ((d - 30.0) / d).max(0.0);
                    let dest = MovePoint { x: lr.x + (e.x - lr.x) * t, y: lr.y + (e.y - lr.y) * t };
                    w.send(&msg::CsMoveRequest {
                        handle: lr.handle,
                        x: lr.x,
                        y: lr.y,
                        cur_time: 0,
                        speed_sync: false,
                        points: vec![dest],
                    })
                    .await?;
                    w.send(&game::CsAttackRequest {
                        handle: lr.handle,
                        target_handle: e.handle,
                    })
                    .await?;
                }
                (e.handle, e.kind)
            } {
                (_, EnterKind::Npc { .. }) => npcs += 1,
                (h, EnterKind::Monster { monster_id, creature, .. }) => {
                    let id = rz_rappelz::rdb::monster_id_decode(monster_id);
                    tracing::info!("[monde] monstre {h} visible (id {id}, {} PV)", creature.hp);
                    first_monster.get_or_insert(h);
                    if let (Some(id), Some(c), 0, false) = (cli.creature_cast, my_summon, creature_casts, cli.creature_self || cli.creature_on_master) {
                        creature_casts = 1;
                        let level = creature_levels.get(&c).and_then(|k| k.get(&i32::from(id))).copied().unwrap_or(1);
                        tracing::info!("[compétence créature] {c} lance {id} niveau {level} sur {h}");
                        w.send(&game::CsSkill { skill_level: level, ..skill(id, c, h) }).await?;
                    }
                    if let (Some(id), None, true) = (cli.cast, cast_target, !cli.cast_creature && !cli.cast_self && cli.cast_on.is_none_or(|on| on == id)) {
                        cast_target = Some(h);
                        w.send(&skill(id, lr.handle, h)).await?;
                    }
                }
                (enter_handle, EnterKind::Player(pl)) => {
                    if !requested && cli.trade_with.as_deref() == Some(pl.name.as_str()) {
                        requested = true;
                        tracing::info!("[échange] demande à {}", pl.name);
                        w.send(&game::Trade { handle: enter_handle, mode: game::trade_mode::REQUEST, ..Default::default() }).await?;
                    }
                    players.push(pl.name)
                }
                (h, EnterKind::Summon { creature, master, code, name, .. }) => {
                    tracing::info!("[invocation] {name} (créature {code}, niveau {}, handle {h}) de {master} apparaît", creature.level);
                    if master == lr.handle {
                        my_summon = Some(h);
                        if let (Some(id), true, None) = (cli.cast, cli.cast_creature, cast_target) {
                            cast_target = Some(h);
                            tracing::info!("[compétence] {id} sur sa créature {h}");
                            w.send(&skill(id, lr.handle, h)).await?;
                        }
                        if let (Some(id), true, None) = (cli.cast, cli.cast_self, cast_target) {
                            cast_target = Some(lr.handle);
                            tracing::info!("[compétence] {id} sur soi, sa créature {h} apparue");
                            w.send(&skill(id, lr.handle, lr.handle)).await?;
                        }
                        let target = match (cli.creature_self, cli.creature_on_master) {
                            (true, _) => Some(h),
                            (_, true) => Some(lr.handle),
                            _ => first_monster,
                        };
                        if let (Some(id), Some(m), 0) = (cli.creature_cast, target, creature_casts) {
                            creature_casts = 1;
                            let level = creature_levels.get(&h).and_then(|k| k.get(&i32::from(id))).copied().unwrap_or(1);
                            tracing::info!("[compétence créature] {h} lance {id} niveau {level} sur {m}");
                            w.send(&game::CsSkill { skill_level: level, ..skill(id, h, m) }).await?;
                        }
                    }
                    if let (true, Some(m)) = (cli.summon_attack && master == lr.handle, first_monster) {
                        tracing::info!("[invocation] la créature attaque {m}");
                        w.send(&game::CsAttackRequest { handle: h, target_handle: m }).await?;
                    }
                    let renamer = [920004i64, 950079].iter().find_map(|c| bag_by_code.get(c).copied());
                    if let (true, Some(item)) = (cli.rename.is_some() && master == lr.handle && !rename_asked, renamer) {
                        rename_asked = true;
                        tracing::info!("[renommage] utilisation de l'objet {item}");
                        w.send(&game::CsUseItem { item_handle: item, target_handle: 0, parameter: String::new() }).await?;
                    }
                    if cli.mount && master == lr.handle && !mount_asked {
                        mount_asked = true;
                        tracing::info!("[monture] envoi de /mount_creature");
                        w.send(&msg::CsChatRequest { target: String::new(), request_id: 0, chat_type: 0, message: "/mount_creature".into() }).await?;
                    }
                    if let (true, Some(&card)) = (cli.unsummon && master == lr.handle, card_of.get(&h)) {
                        w.send(&skill(game::summon_skill::UNSUMMON, lr.handle, card)).await?;
                    }
                }
                (h, EnterKind::Item { code, count, owners, .. }) => {
                    tracing::info!("[sol] objet {h} : code {code} ×{count} (ayant droit {})", owners[0]);
                    if cli.loot {
                        w.send(&game::CsTakeItem { taker_handle: lr.handle, item_handle: h }).await?;
                    }
                }
                (_, _) => {}
            },
            gid::TS_SC_ADD_SUMMON_INFO => {
                login_seen.2 = true;
                let a = game::ScAddSummonInfo::from_packet(&p)?;
                tracing::info!("[invocation] fiche : carte {} → créature {} « {} » niveau {}", a.card_handle, a.code, a.name, a.level);
                card_of.insert(a.summon_handle, a.card_handle);
                let chosen = cli.summon_code.map_or(card_of.len() == 1, |c| c == a.code);
                if chosen && learner.is_none() && (!learn_queue.is_empty() || cli.card_skills) {
                    learner = Some(a.summon_handle);
                    if cli.card_skills {
                        tracing::info!("[compétences créature] dos de la carte {} demandé (452)", a.card_handle);
                        w.send(&game::Handle::<{ gid::TS_CS_SUMMON_CARD_SKILL_LIST }>(a.card_handle)).await?;
                    }
                }
                let wanted = match cli.summon_code {
                    Some(code) => code == a.code && !summoning,
                    None => card_of.len() == 1,
                };
                if cli.summon && wanted {
                    summoning = true;
                    let mut cards = [0; game::FORMATION_SLOTS];
                    cards[0] = a.card_handle;
                    w.send(&game::EquipSummon { open_dialog: 0, cards }).await?;
                    w.send(&skill(game::summon_skill::SUMMON, lr.handle, a.card_handle)).await?;
                }
            }
            gid::TS_SC_SHOW_SUMMON_NAME_CHANGE => {
                let h = game::Handle::<{ gid::TS_SC_SHOW_SUMMON_NAME_CHANGE }>::from_packet(&p)?.0;
                tracing::info!("[renommage] saisie du nom ouverte pour la créature {h}");
                if let Some(name) = &cli.rename {
                    tracing::info!("[renommage] envoi du nom « {name} »");
                    w.send(&game::CsChangeSummonName(name.clone())).await?;
                }
            }
            gid::TS_SC_MOUNT_SUMMON => {
                let m = game::ScMountSummon::from_packet(&p)?;
                tracing::info!("[monture] {} monte {} en ({:.0}, {:.0}), succès {}", m.handle, m.summon_handle, m.x, m.y, m.success);
                // Pas de déplacement avec --unsummon : il annulerait l'incantation de 4002.
                if cli.mount && !cli.unsummon && m.handle == lr.handle && m.success == 1 {
                    let points = vec![MovePoint { x: m.x + 60.0, y: m.y }];
                    w.send(&msg::CsMoveRequest { handle: lr.handle, x: m.x, y: m.y, cur_time: 0, speed_sync: false, points }).await?;
                }
            }
            gid::TS_SC_UNMOUNT_SUMMON => {
                let u = game::ScUnmountSummon::from_packet(&p)?;
                tracing::info!("[monture] {} descend de {}", u.handle, u.summon_handle);
            }
            gid::TS_SC_SUMMON_EVOLUTION => {
                let e = game::ScSummonEvolution::from_packet(&p)?;
                tracing::info!("[évolution] carte {} (créature {}) → forme {} « {} »", e.card_handle, e.summon_handle, e.code, e.name);
            }
            gid::TS_SC_REMOVE_SUMMON_INFO => tracing::info!("[invocation] fiche retirée : carte {}", game::Handle::<{ gid::TS_SC_REMOVE_SUMMON_INFO }>::from_packet(&p)?.0),
            gid::TS_EQUIP_SUMMON => tracing::info!("[invocation] formation {:?}", game::EquipSummon::from_packet(&p)?.cards),
            gid::TS_SC_UNSUMMON => tracing::info!("[invocation] renvoi de {}", game::Handle::<{ gid::TS_SC_UNSUMMON }>::from_packet(&p)?.0),
            gid::TS_SC_SKILL => {
                let s = game::ScSkill::from_packet(&p)?;
                let phase = ["FIRE", "CASTING", "UPDATE", "CANCEL", "REGION_FIRE", "COMPLETE"].get(s.skill_type as usize).copied().unwrap_or("?");
                let int = |o: usize| s.payload.get(o..o + 4).map_or(0, |b| i32::from_le_bytes(b.try_into().unwrap()));
                // Impact : PV finaux en +5, montant en +9 (soin) ou +0xa (dégâts).
                let hit = s.payload.get(9).copied();
                let error = s.payload.get(4..6).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
                if s.caster != lr.handle {
                    // Refus d'une demande de créature : CASTING en erreur (aucun TS_SC_RESULT).
                    if phase == "CASTING" && error != 0 {
                        tracing::info!("[compétence créature] {} refusée à {} : erreur {error}", s.skill_id, s.caster);
                    } else {
                        tracing::info!("[compétence créature] {} {phase} lancée par {} sur {} (PV {}, PM {})", s.skill_id, s.caster, s.target, s.caster_hp, s.caster_mp);
                    }
                    // Seconde demande juste après le FIRE : la recharge doit la refuser.
                    if let (Some(id), "FIRE", 1) = (cli.creature_cast, phase, creature_casts) {
                        creature_casts = 2;
                        let level = creature_levels.get(&s.caster).and_then(|k| k.get(&i32::from(id))).copied().unwrap_or(1);
                        tracing::info!("[compétence créature] {} relance {id} (recharge attendue)", s.caster);
                        w.send(&game::CsSkill { skill_level: level, ..skill(id, s.caster, s.target) }).await?;
                    }
                }
                match (phase, hit) {
                    ("CASTING", _) if error != 0 => tracing::info!("[compétence] {} CASTING refusé : erreur {error}", s.skill_id),
                    ("CASTING", _) => tracing::info!("[compétence] {} CASTING {} cs", s.skill_id, int(0)),
                    ("FIRE", Some(_)) => {
                        // Impacts de taille variable selon leur type (skill_protocol.md §3.1).
                        let n = u16::from_le_bytes([s.payload[7], s.payload[8]]);
                        tracing::info!("[compétence] {} FIRE sur {}, {n} impacts, {} cibles × {} actes, PM {}", s.skill_id, s.target, s.payload[5], s.payload[6], s.caster_mp);
                        let mut o = 9;
                        for _ in 0..n {
                            let Some(&kind) = s.payload.get(o) else { break };
                            match kind {
                                game::skill_hit::RESULT => tracing::info!("[compétence]   → {} : état posé {}", int(o + 1), s.payload.get(o + 5) == Some(&1)),
                                game::skill_hit::ADD_HP => tracing::info!("[compétence]   → {} : soin {} (PV {})", int(o + 1), int(o + 9), int(o + 5)),
                                _ => tracing::info!("[compétence]   → {} : {} dégâts (PV {})", int(o + 1), int(o + 10), int(o + 5)),
                            }
                            o += match kind {
                                0 | 1 => 32,
                                2 => 45,
                                10 => 10,
                                20 | 21 => 13,
                                22 => 25,
                                23 => 23,
                                30 => 19,
                                40 | 41 => 36,
                                42 => 17,
                                _ => break,
                            };
                        }
                    }
                    _ => tracing::info!("[compétence] {} {phase}, PM {}", s.skill_id, s.caster_mp),
                }
                if cli.interrupt && phase == "CASTING" {
                    w.send(&msg::CsMoveRequest { handle: lr.handle, x: lr.x, y: lr.y, cur_time: 0, speed_sync: false, points: vec![MovePoint { x: lr.x + 5.0, y: lr.y }] }).await?;
                }
                if let (true, Some(target), "FIRE", true) = (cli.then_attack, cast_target, phase, s.caster == lr.handle) {
                    tracing::info!("[combat] attaque de {target} après la compétence");
                    w.send(&game::CsAttackRequest { handle: lr.handle, target_handle: target }).await?;
                }
                if let (Some(id), Some(target), "FIRE", Some(secs)) = (cli.cast, cast_target, phase, again) {
                    again = None;
                    tokio::time::sleep(Duration::from_secs(secs)).await;
                    w.send(&skill(id, lr.handle, target)).await?;
                }
                if let (Some(id), Some(target)) = (cli.cast, cast_target) {
                    // Dégâts seulement : relance tant que la cible vit.
                    if phase == "FIRE" && matches!(hit, Some(0..=2)) && int(14) > 0 {
                        tokio::time::sleep(Duration::from_millis(1100)).await;
                        w.send(&skill(id, lr.handle, target)).await?;
                    }
                }
            }
            gid::TS_SC_TAMING_INFO => {
                let t = game::ScTamingInfo::from_packet(&p)?;
                tracing::info!("[apprivoisement] mode {} : dompteur {}, cible {}", t.mode, t.tamer, t.target);
            }
            gid::TS_SC_STATE => {
                let s = game::ScState::from_packet(&p)?;
                tracing::info!("[état] porteur {} : code {} niveau {} (instance {}, {} cs)", s.handle, s.state_code, s.state_level, s.state_handle, s.remain_time - s.start_time as i32);
            }
            gid::TS_SC_ITEM_COOL_TIME => {
                let c = game::ScItemCoolTime::from_packet(&p)?;
                let running: Vec<(usize, i32)> = c.cool_time.iter().enumerate().filter(|(_, v)| **v > 0).map(|(i, v)| (i + 1, *v)).collect();
                tracing::info!("[objet] recharges (groupe, cs) : {running:?}");
            }
            gid::TS_SC_DESTROY_ITEM => tracing::info!("[objet] {} détruit", game::ScDestroyItem::from_packet(&p)?.0),
            gid::TS_SC_UPDATE_ITEM_COUNT => {
                let u = game::ScUpdateItemCount::from_packet(&p)?;
                tracing::info!("[objet] {} : reste {}", u.item_handle, u.count);
            }
            gid::TS_SC_AURA => {
                let a = game::ScAura::from_packet(&p)?;
                tracing::info!("[bascule] compétence {} active : {}", a.skill_id, a.active);
            }
            gid::TS_SC_HPMP => {
                let v = game::ScHpMp::from_packet(&p)?;
                if v.handle != lr.handle {
                    // Autre joueur, créature (fiche du maître) ou monstre.
                    tracing::info!("[vitaux] {} : PV {}/{} PM {}/{} (montant {}, affiché {})", v.handle, v.hp, v.max_hp, v.mp, v.max_mp, v.add_hp, v.need_to_display);
                } else {
                    tracing::info!("[vitaux] PV {}/{} PM {}/{} (montant {}, affiché {})", v.hp, v.max_hp, v.mp, v.max_mp, v.add_hp, v.need_to_display);
                    if let (0, Some(kind)) = (v.hp, cli.resurrect) {
                        tokio::time::sleep(Duration::from_secs(6)).await;
                        tracing::info!("[mort] demande de résurrection, type {kind}");
                        w.send(&game::CsResurrection { handle: 0, res_type: kind }).await?;
                    }
                }
            }
            gid::TS_SC_STATE_DAMAGE => {
                let d = game::ScStateDamage::from_packet(&p)?;
                tracing::info!("[état] tic {} sur {} : type {} valeur {} → {} (total {}, fin {})", d.state_code, d.target, d.kind, d.value, d.result, d.total, d.last);
            }
            id::TS_SC_STAT_INFO => {
                let s = msg::ScStatInfo::from_packet(&p)?;
                if let Some(c) = s.combat_stats() {
                    let base: Vec<i16> = (1..8).map(|n| i16::from_le_bytes([s.stats[2 * n], s.stats[2 * n + 1]])).collect();
                    let weight = i32::from_le_bytes(s.stats[0x3e..0x42].try_into().unwrap());
                    tracing::info!("[stats] attaque {} défense {} vitesse {} FOR/VIT/DEX/AGI/INT/SAG/CHA {base:?} poids {weight}", c.attack, c.defence, c.move_speed);
                }
            }
            gid::TS_SC_TAKE_ITEM_RESULT => {
                let r = game::ScTakeItemResult::from_packet(&p)?;
                tracing::info!("[sol] ramassage : objet {} par {}", r.0, r.1);
            }
            gid::TS_SC_ITEM_DROP_INFO => {
                let r = game::ScItemDropInfo::from_packet(&p)?;
                tracing::info!("[sol] butin : monstre {} → objet {}", r.0, r.1);
            }
            gid::TS_SC_DROP_RESULT => {
                let r = game::ScDropResult::from_packet(&p)?;
                tracing::info!("[sol] dépôt de {} : {}", r.item_handle, r.is_success);
            }
            id::TS_SC_RESULT => {
                let r = msg::ScResult::from_packet(&p)?;
                tracing::info!("[résultat] requête {} → {} (valeur {})", r.request, r.result, r.value);
                // Apprentissage refusé : on passe à la compétence suivante de la file.
                if r.request == gid::TS_CS_LEARN_SKILL && r.result != 0 {
                    if let (Some(h), Some(id)) = (learner, learn_queue.pop_front()) {
                        let level = creature_levels.get(&h).and_then(|k| k.get(&id)).copied().unwrap_or(0) + 1;
                        tracing::info!("[compétences créature] apprentissage {id} niveau {level} pour {h}");
                        w.send(&game::CsLearnSkill { target: h, skill_id: id, base_random_skill_id: 0, skill_level: i16::from(level) }).await?;
                    }
                }
            }
            id::TS_SC_LEAVE => tracing::info!("[monde] départ de {}", msg::ScLeave::from_packet(&p)?.handle),
            gid::TS_TRADE => {
                use game::trade_mode as tm;
                let t = game::Trade::from_packet(&p)?;
                tracing::info!("[échange] reçu mode {} de {} (objet {} ×{})", t.mode, t.handle, t.item.code, t.item.count);
                match t.mode {
                    tm::REQUEST if cli.trade_accept && trade_partner.is_none() => {
                        trade_partner = Some(t.handle);
                        w.send(&game::Trade { handle: t.handle, mode: tm::ACCEPT, ..Default::default() }).await?;
                    }
                    tm::BEGIN => {
                        trade_partner = Some(t.handle);
                        if cli.trade_with.is_some() {
                            if let Some(&h) = bag.first() {
                                let item = game::ItemInfo { handle: h, count: 1, ..Default::default() };
                                w.send(&game::Trade { handle: t.handle, mode: tm::ADD_ITEM, item }).await?;
                            }
                            let item = game::ItemInfo { count: 50, ..Default::default() };
                            w.send(&game::Trade { handle: t.handle, mode: tm::ADD_GOLD, item }).await?;
                        }
                        w.send(&game::Trade { handle: t.handle, mode: tm::FREEZE, ..Default::default() }).await?;
                    }
                    tm::FREEZE => {
                        frozen.insert(t.handle);
                        if frozen.len() == 2 {
                            w.send(&game::Trade { handle: trade_partner.unwrap_or(0), mode: tm::CONFIRM, ..Default::default() }).await?;
                        }
                    }
                    tm::CONFIRM => {
                        confirmed.insert(t.handle);
                        if confirmed.len() == 2 && !processed {
                            processed = true;
                            w.send(&game::Trade { handle: trade_partner.unwrap_or(0), mode: tm::PROCESS, ..Default::default() }).await?;
                            if cli.vanish {
                                tracing::info!("[échange] connexion coupée après validation");
                                std::process::exit(0);
                            }
                        }
                    }
                    tm::PROCESS => tracing::info!("[échange] terminé"),
                    _ => {}
                }
            }
            gid::TS_SC_OPEN_STORAGE => {
                tracing::info!("[entrepôt] ouvert ({})", game::ScOpenStorage::from_packet(&p)?.0);
                if let Some(&h) = bag.first() {
                    w.send(&game::CsStorage { item_handle: h, mode: game::storage_mode::DEPOSIT_ITEM, count: 0 }).await?;
                }
                w.send(&game::CsStorage { item_handle: 0, mode: game::storage_mode::DEPOSIT_GOLD, count: 100 }).await?;
                w.send(&game::CsStorage { item_handle: 0, mode: game::storage_mode::CLOSE, count: 0 }).await?;
            }
            id::TS_SC_PROPERTY => {
                let pr = msg::ScProperty::from_packet(&p)?;
                if pr.name == "storage_gold" {
                    tracing::info!("[entrepôt] rupees stockées : {}", pr.value);
                }
                if let Some(text) = &pr.text {
                    tracing::info!(
                        "[réglage] reçu {} ({} octets, après inventaire {}, compétences {}, créatures {}) : {}",
                        pr.name,
                        text.len(),
                        login_seen.0,
                        login_seen.1,
                        login_seen.2,
                        escape(text)
                    );
                }
            }
            id::TS_SC_MOVE => {
                moves += 1;
                let m = msg::ScMove::from_packet(&p)?;
                if cli.mount && m.handle == lr.handle {
                    tracing::info!("[monture] déplacement du joueur à la vitesse {}", m.speed);
                }
            }
            id::TS_SC_CHAT_LOCAL => chats.push(msg::ScChatLocal::from_packet(&p)?.message),
            id::TS_SC_CHAT => {
                let c = msg::ScChat::from_packet(&p)?;
                if c.sender == "@PARTY" && c.chat_type == 100 {
                    // Groupe du client SFrame : texte `COMMANDE|champ|…` (et annonces TAMING_…).
                    tracing::info!("[groupe] {}", c.message);
                    let f: Vec<&str> = c.message.split('|').collect();
                    if cli.party_accept && f.len() >= 5 && f[0] == "INVITE" {
                        let reply = format!("/pjoin {} {}", f[3], f[4]);
                        tracing::info!("[groupe] réponse : {reply}");
                        w.send(&msg::CsChatRequest { target: String::new(), request_id: 0, chat_type: 0, message: reply }).await?;
                    }
                } else if c.sender == "@GUILD" && c.chat_type == 110 {
                    // Guilde du client SFrame : même forme de texte.
                    tracing::info!("[guilde] {}", c.message);
                    let f: Vec<&str> = c.message.split('|').collect();
                    if cli.guild_accept && f.len() >= 5 && f[0] == "INVITE" {
                        let reply = format!("/gjoin {} {}", f[3], f[4]);
                        tracing::info!("[guilde] réponse : {reply}");
                        w.send(&msg::CsChatRequest { target: String::new(), request_id: 0, chat_type: 0, message: reply }).await?;
                    }
                } else if c.sender == "@FRIEND" && c.chat_type == 140 {
                    // Amis et liste noire du client SFrame : FLIST, FSTATUS, DLIST.
                    tracing::info!("[amis] {}", c.message);
                } else {
                    chats.push(format!("{} : {}", c.sender, c.message));
                }
            }
            id::TS_TIMESYNC => {}
            gid::TS_SC_INVENTORY => {
                login_seen.0 = true;
                for it in game::ScInventory::from_packet(&p)?.items {
                    if it.summon_code != 0 && it.socket != [0; 4] {
                        tracing::info!("[inventaire] carte {} : identifiant {}, niveaux de stade {:?}", it.handle, it.socket[0], &it.socket[1..]);
                    }
                    tracing::info!(
                        "[inventaire] objet {} (code {}, ×{}, position {}, créature {})",
                        it.handle,
                        it.code,
                        it.count,
                        it.wear_position,
                        it.summon_code
                    );
                    if it.wear_position == game::WEAR_NONE {
                        bag.push(it.handle);
                        bag_by_code.insert(it.code as i64, it.handle);
                    }
                    if cli.use_item.is_some_and(|c| c as i64 == it.code as i64) && !used {
                        used = true;
                        tracing::info!("[objet] utilisation de {} (code {})", it.handle, it.code);
                        w.send(&game::CsUseItem { item_handle: it.handle, target_handle: 0, parameter: String::new() }).await?;
                        if let Some(secs) = cli.again {
                            tokio::time::sleep(Duration::from_secs(secs)).await;
                            tracing::info!("[objet] seconde utilisation");
                            w.send(&game::CsUseItem { item_handle: it.handle, target_handle: 0, parameter: String::new() }).await?;
                        }
                    }
                }
                if let (true, Some(&h)) = (cli.drop, bag.first()) {
                    w.send(&game::CsDropItem { item_handle: h, count: 1 }).await?;
                }
                if let (Some(pos), Some(&h)) = (cli.equip, bag.first()) {
                    w.send(&game::CsPutOnItem {
                        position: pos,
                        item_handle: h,
                        target_handle: lr.handle,
                    })
                    .await?;
                }
            }
            gid::TS_SC_ITEM_WEAR_INFO => {
                let iw = game::ScItemWearInfo::from_packet(&p)?;
                tracing::info!(
                    "[équipement] objet {} → position {}",
                    iw.item_handle,
                    iw.wear_position
                );
            }
            gid::TS_SC_WEAR_INFO => {
                let wi = game::ScWearInfo::from_packet(&p)?;
                let worn: Vec<_> = wi
                    .wear_info
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| **c != 0)
                    .collect();
                tracing::info!("[équipement] apparence de {} : {worn:?}", wi.handle);
            }
            gid::TS_SC_GOLD_UPDATE => {
                tracing::info!("[or] {} rupees", game::ScGoldUpdate::from_packet(&p)?.gold)
            }
            gid::TS_SC_EXP_UPDATE => {
                let e = game::ScExpUpdate::from_packet(&p)?;
                if card_of.contains_key(&e.handle) {
                    tracing::info!("[exp] créature {} : {} EXP, {} JP", e.handle, e.exp, e.jp);
                } else {
                    tracing::info!("[exp] {} EXP, {} JP", e.exp, e.jp);
                }
            }
            gid::TS_SC_SKILL_LIST => {
                login_seen.1 = true;
                let l = game::ScSkillList::from_packet(&p)?;
                if card_of.contains_key(&l.target) {
                    let list: Vec<(i32, u8)> = l.skills.iter().map(|s| (s.skill_id, s.current_skill_level)).collect();
                    tracing::info!("[compétences créature] {} (type {}) : {list:?}", l.target, l.modification_type);
                    let cool: Vec<(i32, u32, u32)> =
                        l.skills.iter().filter(|s| s.remain_cool_time > 0).map(|s| (s.skill_id, s.total_cool_time, s.remain_cool_time)).collect();
                    if !cool.is_empty() {
                        tracing::info!("[compétences créature] recharges (id, total, reste) en cs : {cool:?}");
                    }
                    let known = creature_levels.entry(l.target).or_default();
                    if l.modification_type == 1 {
                        known.clear();
                    }
                    known.extend(list);
                    if Some(l.target) == learner {
                        if let Some(id) = learn_queue.pop_front() {
                            let level = known.get(&id).copied().unwrap_or(0) + 1;
                            tracing::info!("[compétences créature] apprentissage {id} niveau {level} pour {}", l.target);
                            w.send(&game::CsLearnSkill { target: l.target, skill_id: id, base_random_skill_id: 0, skill_level: i16::from(level) }).await?;
                        }
                    }
                }
            }
            gid::TS_SC_SKILL_LEVEL_LIST => {
                tracing::info!("[compétences créature] dos de la carte (451) : {:?}", game::ScSkillLevelList::from_packet(&p)?.skills);
            }
            gid::TS_SC_LEVEL_UPDATE => {
                tracing::info!("[niveau] {}", game::ScLevelUpdate::from_packet(&p)?.level)
            }
            gid::TS_SC_ATTACK_EVENT => {
                let a = game::ScAttackEvent::from_packet(&p)?;
                hits += 1;
                if let Some(i) = a.attacks.first() {
                    tracing::info!(
                        "[combat] {} frappe {} : {} dégâts (PV cible {})",
                        a.attacker,
                        a.target,
                        i.damage,
                        i.target_hp
                    );
                }
            }
            gid::TS_SC_DIALOG => {
                let d = game::ScDialog::from_packet(&p)?;
                tracing::info!("[pnj] {} : « {} » menu {:?}", d.title, d.text, d.menu);
                let quest_step = d.menu.iter().find_map(|(label, t)| {
                    if cli.quest.is_some_and(|c| *t == format!("quest_show|{c}") || *t == game::QuestTrigger::start(c)) {
                        Some(t.clone())
                    } else if label == "REWARD" && cli.quest.is_some_and(|c| *t == c.to_string()) {
                        // La fenêtre de récompense du client formate elle-même ce trigger.
                        Some(format!("end_quest( {t}, -1 )"))
                    } else {
                        None
                    }
                });
                // Évolution : confirmation, puis choix d'une créature, puis menu.
                let evolution = ["creature_evolution_confirm(", "creature_evolution(", "creature_evolution_list()"]
                    .iter()
                    .find_map(|prefix| d.menu.iter().find(|(_, t)| t.starts_with(prefix)).map(|(_, t)| t.clone()));
                if let (true, Some(trigger)) = (cli.evolve, evolution) {
                    tracing::info!("[évolution] choix « {trigger} »");
                    w.send(&game::CsDialog { trigger }).await?;
                } else if cli.storage && d.menu.iter().any(|(_, t)| t.starts_with("open_storage()")) {
                    tracing::info!("[entrepôt] choix « open_storage() »");
                    w.send(&game::CsDialog { trigger: "open_storage()".into() }).await?;
                } else if let Some(trigger) = quest_step {
                    tracing::info!("[quête] choix « {trigger} »");
                    w.send(&game::CsDialog { trigger }).await?;
                } else if let (Some(_), Some(next)) = (cli.quest, npc_queue.pop_front()) {
                    w.send(&game::Handle::<{ gid::TS_CS_CONTACT }>(next)).await?;
                } else if d.menu.iter().any(|(_, t)| t == "market") {
                    w.send(&game::CsDialog {
                        trigger: "market".into(),
                    })
                    .await?;
                }
            }
            gid::TS_SC_MARKET => {
                let m = game::ScMarket::from_packet(&p)?;
                tracing::info!(
                    "[boutique] {} article(s) : {:?}",
                    m.items.len(),
                    m.items
                        .iter()
                        .map(|i| (i.code, i.price))
                        .collect::<Vec<_>>()
                );
                if let Some(first) = m.items.first() {
                    w.send(&game::CsBuyItem {
                        item_code: first.code,
                        count: 1,
                    })
                    .await?;
                }
            }
            gid::TS_SC_QUEST_LIST => {
                let l = game::ScQuestList::from_packet(&p)?;
                for q in &l.active {
                    tracing::info!("[quête] liste : {} statut {:?} progression {}", q.code, q.status, q.progress);
                }
                if l.active.is_empty() {
                    tracing::info!("[quête] liste vide");
                }
            }
            gid::TS_SC_QUEST_STATUS => {
                let s = game::ScQuestStatus::from_packet(&p)?;
                tracing::info!("[quête] mise à jour : {} statut {:?} progression {}", s.code, s.status, s.progress);
            }
            other => tracing::debug!("[monde] paquet {other}"),
        }
    }
    tracing::info!("[combat] {hits} TS_SC_ATTACK_EVENT reçus");
    tracing::info!(
        "[monde] PNJ visibles : {npcs}, joueurs visibles : {players:?}, TS_SC_MOVE reçus : {moves}"
    );
    for c in &chats {
        tracing::info!("[chat] {c}");
    }
    w.send(&msg::Empty::<{ id::TS_CS_LOGOUT }>).await?;
    let _ = expect(&mut r, id::TS_SC_RESULT).await;
    tracing::info!("[monde] déconnexion propre");
    Ok(())
}
