//! Traduction des textes de l'auteur d'un build avec DeepL, grâce à la clé d'API du joueur.
//!
//! Seuls les mots du texte partent chez DeepL ; la mise en forme (gras, listes, liens, pastilles
//! du jeu) reste celle du document d'origine, dont chaque morceau de texte est traduit à sa
//! place. Les traductions sont gardées sur le disque, une par texte et par langue : un texte
//! n'est jamais traduit deux fois (le quota de DeepL se compte en caractères).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::art::USER_AGENT;
use crate::i18n::Lang;

type Res<T> = Result<T, String>;

/// DeepL accepte 50 textes par requête et 128 Kio de corps ; on reste en dessous.
const MAX_TEXTS: usize = 50;
const MAX_BYTES: usize = 60_000;

/// Langue cible de DeepL pour la langue de l'interface.
pub fn target(lang: Lang) -> &'static str {
    match lang {
        Lang::Fr => "FR",
        Lang::En => "EN-US",
    }
}

/// Les clés gratuites finissent par « :fx » et ont leur propre serveur.
fn base_url(key: &str) -> String {
    // Développement : `POE2_TRACKER_DEEPL_URL=http://127.0.0.1:8099` vise un faux serveur DeepL.
    // Jamais dans une version publiée : la clé du joueur partirait à l'adresse donnée.
    #[cfg(debug_assertions)]
    if let Ok(url) = std::env::var("POE2_TRACKER_DEEPL_URL") {
        return url.trim_end_matches('/').to_string();
    }
    if key.trim().ends_with(":fx") { "https://api-free.deepl.com" } else { "https://api.deepl.com" }.to_string()
}

fn auth(key: &str) -> String {
    format!("DeepL-Auth-Key {}", key.trim())
}

fn describe(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(403, _) => tr!("clé DeepL refusée").to_string(),
        ureq::Error::Status(456, _) => tr!("quota DeepL épuisé pour ce mois").to_string(),
        ureq::Error::Status(429, _) => tr!("trop de requêtes DeepL, réessaie dans un instant").to_string(),
        ureq::Error::Status(code, _) => tr!("DeepL a répondu {code}", code),
        ureq::Error::Transport(t) => tr!("DeepL injoignable : {err}", err = t),
    }
}

/// Caractères déjà traduits ce mois-ci et plafond du compte DeepL ; vérifie aussi que la clé est bonne.
pub fn usage(key: &str) -> Res<(u64, u64)> {
    usage_at(&base_url(key), key)
}

fn usage_at(base: &str, key: &str) -> Res<(u64, u64)> {
    let r: Value = ureq::get(&format!("{base}/v2/usage"))
        .set("Authorization", &auth(key))
        .set("User-Agent", USER_AGENT)
        .timeout(Duration::from_secs(20))
        .call()
        .map_err(describe)?
        .into_json()
        .map_err(|e| e.to_string())?;
    Ok((r["character_count"].as_u64().unwrap_or(0), r["character_limit"].as_u64().unwrap_or(0)))
}

/// Envoie les textes à DeepL, par lots, et rend leurs traductions dans le même ordre.
fn translate_texts(base: &str, key: &str, target: &str, texts: &[String]) -> Res<Vec<String>> {
    let mut out = Vec::with_capacity(texts.len());
    let mut start = 0;
    while start < texts.len() {
        let mut end = start;
        let mut bytes = 0;
        while end < texts.len() && end - start < MAX_TEXTS && (end == start || bytes + texts[end].len() <= MAX_BYTES) {
            bytes += texts[end].len();
            end += 1;
        }
        let r: Value = ureq::post(&format!("{base}/v2/translate"))
            .set("Authorization", &auth(key))
            .set("User-Agent", USER_AGENT)
            .timeout(Duration::from_secs(60))
            .send_json(json!({ "text": &texts[start..end], "target_lang": target, "preserve_formatting": true }))
            .map_err(describe)?
            .into_json()
            .map_err(|e| e.to_string())?;
        let got: Vec<String> = r["translations"].as_array().into_iter().flatten().map(|t| t["text"].as_str().unwrap_or_default().to_string()).collect();
        if got.len() != end - start {
            return Err(tr!("réponse de DeepL inattendue").to_string());
        }
        out.extend(got);
        start = end;
    }
    Ok(out)
}

/// Morceaux de texte à traduire d'un document Lexical, dans l'ordre du document.
fn collect(node: &Value, out: &mut Vec<String>) {
    if node["type"] == "text" {
        if let Some(t) = node["text"].as_str().filter(|t| !t.trim().is_empty()) {
            out.push(t.trim().to_string());
        }
    }
    for c in node["children"].as_array().into_iter().flatten() {
        collect(c, out);
    }
}

/// Remet les traductions (dans l'ordre de `collect`) dans le document.
fn replace(node: &mut Value, texts: &mut impl Iterator<Item = String>) {
    if node["type"] == "text" && node["text"].as_str().is_some_and(|t| !t.trim().is_empty()) {
        if let Some(t) = texts.next() {
            // DeepL rogne les espaces des bouts : ceux du texte d'origine sont remis.
            let old = node["text"].as_str().unwrap_or_default();
            let lead = &old[..old.len() - old.trim_start().len()];
            let trail = &old[old.trim_end().len()..];
            node["text"] = Value::String(format!("{lead}{t}{trail}"));
        }
    }
    if let Some(children) = node["children"].as_array_mut() {
        for c in children {
            replace(c, texts);
        }
    }
}

/// Document traduit : même structure, textes dans la langue cible.
fn translate_doc(base: &str, key: &str, target: &str, doc: &Value) -> Res<Value> {
    let mut texts = Vec::new();
    collect(&doc["root"], &mut texts);
    let translated = translate_texts(base, key, target, &texts)?;
    let mut out = doc.clone();
    replace(&mut out["root"], &mut translated.into_iter());
    Ok(out)
}

/// « 1 234 567 » : les milliers séparés d'une espace insécable.
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('\u{a0}');
        }
        out.push(c);
    }
    out
}

/// Caractères restants au compte, ou `None` quand DeepL n'en donne pas le plafond.
pub fn remaining((used, limit): (u64, u64)) -> Option<u64> {
    (limit > 0).then(|| limit.saturating_sub(used))
}

/// Où en est la traduction d'un texte.
pub enum State {
    Ready(Value),
    Pending,
    Failed(String),
}

/// Traductions des textes d'auteur : celles du disque, et celles en cours chez DeepL.
pub struct Translator {
    dir: PathBuf,
    cache: HashMap<String, Value>,
    pending: HashMap<String, Receiver<Res<Value>>>,
    failed: HashMap<String, String>,
    /// Quota du compte (utilisé, plafond), tel que DeepL le donne.
    usage: Option<(u64, u64)>,
    usage_rx: Option<Receiver<Res<(u64, u64)>>>,
    /// Clé pour laquelle `usage` a été lu ; vide tant que rien n'est demandé.
    usage_key: String,
    /// Une traduction vient de finir : le quota a bougé.
    usage_stale: bool,
    /// Serveur imposé (tests) ; sinon celui de la clé.
    server: Option<String>,
}

impl Translator {
    pub fn new(cache_dir: PathBuf) -> Translator {
        Translator { dir: cache_dir.join("translations"), cache: HashMap::new(), pending: HashMap::new(), failed: HashMap::new(), usage: None, usage_rx: None, usage_key: String::new(), usage_stale: false, server: None }
    }

    fn server(&self, key: &str) -> String {
        self.server.clone().unwrap_or_else(|| base_url(key))
    }

    /// Identifiant d'une traduction : le texte d'origine (son empreinte) et la langue cible.
    fn id(doc: &Value, target: &str) -> String {
        let hash = Sha256::digest(doc.to_string().as_bytes());
        let hex: String = hash.iter().take(12).map(|b| format!("{b:02x}")).collect();
        format!("{hex}-{target}")
    }

    /// Traduction du document, lancée au premier appel (une fois seulement, tant qu'elle n'a pas
    /// échoué).
    pub fn get(&mut self, doc: &Value, target: &str, key: &str, ctx: &eframe::egui::Context) -> State {
        let id = Translator::id(doc, target);
        if let Some(v) = self.cache.get(&id) {
            return State::Ready(v.clone());
        }
        if let Some(rx) = self.pending.get(&id) {
            match rx.try_recv() {
                Ok(Ok(v)) => {
                    self.pending.remove(&id);
                    let _ = std::fs::create_dir_all(&self.dir);
                    let _ = std::fs::write(self.dir.join(format!("{id}.json")), v.to_string());
                    self.cache.insert(id, v.clone());
                    self.usage_stale = true;
                    return State::Ready(v);
                }
                Ok(Err(e)) => {
                    self.pending.remove(&id);
                    self.failed.insert(id, e.clone());
                    self.usage_stale = true;
                    return State::Failed(e);
                }
                Err(TryRecvError::Empty) => return State::Pending,
                // Fil mort sans réponse : on relance plus bas.
                Err(TryRecvError::Disconnected) => {
                    self.pending.remove(&id);
                }
            }
        }
        if let Some(e) = self.failed.get(&id) {
            return State::Failed(e.clone());
        }
        if let Some(v) = std::fs::read(self.dir.join(format!("{id}.json"))).ok().and_then(|d| serde_json::from_slice::<Value>(&d).ok()) {
            self.cache.insert(id, v.clone());
            return State::Ready(v);
        }
        let (tx, rx) = channel();
        let base = self.server(key);
        let (doc, key, target, ctx) = (doc.clone(), key.to_string(), target.to_string(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(translate_doc(&base, &key, &target, &doc));
            ctx.request_repaint();
        });
        self.pending.insert(id, rx);
        State::Pending
    }

    /// Quota du compte DeepL : relu une fois par clé, puis après chaque traduction faite.
    pub fn usage(&mut self, key: &str, ctx: &eframe::egui::Context) -> Option<(u64, u64)> {
        if let Some(rx) = &self.usage_rx {
            match rx.try_recv() {
                Ok(r) => {
                    self.usage_rx = None;
                    if let Ok(u) = r {
                        self.usage = Some(u);
                    }
                }
                Err(TryRecvError::Empty) => return self.usage,
                Err(TryRecvError::Disconnected) => self.usage_rx = None,
            }
        }
        if self.usage_key != key || self.usage_stale {
            if self.usage_key != key {
                self.usage = None;
            }
            self.usage_key = key.to_string();
            self.usage_stale = false;
            let (tx, rx) = channel();
            let base = self.server(key);
            let (key, ctx) = (key.to_string(), ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(usage_at(&base, &key));
                ctx.request_repaint();
            });
            self.usage_rx = Some(rx);
        }
        self.usage
    }

    /// Oublie les échecs : la prochaine demande réessaie.
    pub fn retry(&mut self) {
        self.failed.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    fn doc() -> Value {
        serde_json::from_str(
            r#"{"root": {"children": [
                {"type": "paragraph", "children": [
                    {"type": "text", "text": "Use ", "format": 0},
                    {"type": "static-data-widget", "label": "Ice Nova", "groupId": "activeSkillGems"},
                    {"type": "text", "text": "   "},
                    {"type": "link", "url": "https://x", "children": [{"type": "text", "text": "video", "format": 2}]}
                ]},
                {"type": "list", "children": [{"type": "listitem", "children": [{"type": "text", "text": "Level up"}]}]}
            ]}}"#,
        )
        .unwrap()
    }

    #[test]
    fn collects_and_replaces_in_order() {
        let d = doc();
        let mut texts = Vec::new();
        collect(&d["root"], &mut texts);
        // Les espaces seuls et les pastilles du jeu ne partent pas chez DeepL.
        assert_eq!(texts, ["Use", "video", "Level up"]);
        let mut out = d.clone();
        replace(&mut out["root"], &mut texts.iter().map(|t| t.to_uppercase()));
        let mut back = Vec::new();
        collect(&out["root"], &mut back);
        // Le texte rendu est rogné pour DeepL ; les espaces du document restent à leur place.
        assert_eq!(back, ["USE", "VIDEO", "LEVEL UP"]);
        assert_eq!(out["root"]["children"][0]["children"][0]["text"], "USE ");
        assert_eq!(out["root"]["children"][0]["children"][1]["label"], "Ice Nova");
        assert_eq!(out["root"]["children"][0]["children"][3]["children"][0]["format"], 2);
    }

    #[test]
    fn quota_display() {
        assert_eq!(thousands(1_234_567), "1\u{a0}234\u{a0}567");
        assert_eq!(thousands(12), "12");
        assert_eq!(remaining((100, 500_000)), Some(499_900));
        assert_eq!(remaining((600_000, 500_000)), Some(0));
        assert_eq!(remaining((5, 0)), None);
    }

    #[test]
    fn free_keys_use_the_free_server() {
        assert!(base_url("abc:fx").contains("api-free"));
        assert!(!base_url("abc").contains("api-free"));
    }

    #[test]
    fn id_depends_on_text_and_language() {
        let d = doc();
        assert_ne!(Translator::id(&d, "FR"), Translator::id(&d, "EN-US"));
        assert_eq!(Translator::id(&d, "FR"), Translator::id(&doc(), "FR"));
    }

    /// Faux DeepL : répond `replies` dans l'ordre (statut, corps) et rend les requêtes reçues.
    fn server(replies: Vec<(u16, String)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            replies
                .into_iter()
                .map(|(status, body)| {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let (mut head, mut length) = (String::new(), 0);
                    loop {
                        let mut line = String::new();
                        reader.read_line(&mut line).unwrap();
                        if line == "\r\n" || line.is_empty() {
                            break;
                        }
                        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                            length = v.trim().parse().unwrap();
                        }
                        head.push_str(&line);
                    }
                    let mut sent = vec![0; length];
                    reader.read_exact(&mut sent).unwrap();
                    write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                    head + &String::from_utf8(sent).unwrap()
                })
                .collect()
        });
        (url, handle)
    }

    fn translations(texts: &[String]) -> (u16, String) {
        (200, json!({ "translations": texts.iter().map(|t| json!({ "text": t.to_uppercase() })).collect::<Vec<_>>() }).to_string())
    }

    fn translator(name: &str, url: &str) -> Translator {
        let dir = std::env::temp_dir().join(format!("poe2-translate-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut t = Translator::new(dir);
        t.server = Some(url.to_string());
        t
    }

    fn wait(t: &mut Translator, d: &Value) -> State {
        let ctx = eframe::egui::Context::default();
        for _ in 0..500 {
            match t.get(d, "FR", "k", &ctx) {
                State::Pending => std::thread::sleep(Duration::from_millis(10)),
                s => return s,
            }
        }
        panic!("traduction jamais arrivée");
    }

    #[test]
    fn texts_are_sent_in_batches_and_come_back_in_order() {
        let texts: Vec<String> = (0..MAX_TEXTS + 1).map(|i| format!("t{i}")).collect();
        let (url, h) = server(vec![translations(&texts[..MAX_TEXTS]), translations(&texts[MAX_TEXTS..])]);
        let got = translate_texts(&url, " k ", "FR", &texts).unwrap();
        assert_eq!(got, texts.iter().map(|t| t.to_uppercase()).collect::<Vec<_>>());
        let sent = h.join().unwrap();
        assert!(sent[0].contains("Authorization: DeepL-Auth-Key k\r\n"));
        assert!(sent[0].contains(r#""target_lang":"FR""#));
        assert!(sent[1].contains(r#""text":["t50"]"#));
    }

    #[test]
    fn big_texts_are_split_by_size() {
        let texts = vec!["a".repeat(MAX_BYTES), "b".to_string()];
        let (url, h) = server(vec![translations(&texts[..1]), translations(&texts[1..])]);
        assert_eq!(translate_texts(&url, "k", "FR", &texts).unwrap().len(), 2);
        h.join().unwrap();
    }

    #[test]
    fn errors_are_explained() {
        let texts = vec!["a".to_string()];
        for (status, message) in [(403, tr!("clé DeepL refusée")), (456, tr!("quota DeepL épuisé pour ce mois")), (429, tr!("trop de requêtes DeepL, réessaie dans un instant"))] {
            let (url, h) = server(vec![(status, "{}".to_string())]);
            assert_eq!(translate_texts(&url, "k", "FR", &texts).unwrap_err(), message);
            h.join().unwrap();
        }
        // Moins de traductions que de textes : rien n'est remis de travers.
        let (url, h) = server(vec![(200, r#"{"translations": []}"#.to_string())]);
        assert_eq!(translate_texts(&url, "k", "FR", &texts).unwrap_err(), tr!("réponse de DeepL inattendue"));
        h.join().unwrap();
    }

    #[test]
    fn usage_is_read_from_the_account() {
        let (url, h) = server(vec![(200, r#"{"character_count": 12, "character_limit": 500000}"#.to_string())]);
        assert_eq!(usage_at(&url, "k"), Ok((12, 500_000)));
        assert!(h.join().unwrap()[0].starts_with("GET /v2/usage "));
    }

    #[test]
    fn a_text_is_translated_only_once() {
        let d = doc();
        let texts = ["Use", "video", "Level up"].map(String::from);
        let (url, h) = server(vec![translations(&texts)]);
        let mut t = translator("once", &url);
        let State::Ready(v) = wait(&mut t, &d) else { panic!("échec") };
        assert_eq!(v["root"]["children"][0]["children"][0]["text"], "USE ");
        h.join().unwrap();
        // Le serveur est fermé : un nouveau traducteur relit la traduction sur le disque.
        let mut again = Translator::new(t.dir.parent().unwrap().to_path_buf());
        again.server = Some(url);
        assert!(matches!(wait(&mut again, &d), State::Ready(w) if w == v));
        let _ = std::fs::remove_dir_all(t.dir.parent().unwrap());
    }

    #[test]
    fn a_failure_is_kept_until_retry() {
        let d = doc();
        let texts = ["Use", "video", "Level up"].map(String::from);
        let (url, h) = server(vec![(456, "{}".to_string()), translations(&texts)]);
        let mut t = translator("retry", &url);
        assert!(matches!(wait(&mut t, &d), State::Failed(_)));
        // Sans « Réessayer », rien ne repart chez DeepL.
        assert!(matches!(wait(&mut t, &d), State::Failed(_)));
        t.retry();
        assert!(matches!(wait(&mut t, &d), State::Ready(_)));
        assert_eq!(h.join().unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(t.dir.parent().unwrap());
    }
}
