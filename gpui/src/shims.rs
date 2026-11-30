//! What the shared data layer (`../src/live.rs`, `person.rs`) expects from the egui app's UI modules.

pub mod avatar {
    use std::collections::HashMap;
    use std::sync::Mutex;

    static VERSIONS: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);

    fn key(email: &str) -> String {
        email.trim().to_lowercase()
    }

    /// Picture versions learnt from a room (`avatars`) or /api/me. A version only moves forward.
    pub fn learn<'a>(pairs: impl IntoIterator<Item = (&'a str, u64)>) {
        let mut g = VERSIONS.lock().unwrap_or_else(|e| e.into_inner());
        let map = g.get_or_insert_with(HashMap::new);
        for (email, v) in pairs {
            if v > 0 {
                let e = map.entry(key(email)).or_default();
                *e = (*e).max(v);
            }
        }
    }

    pub fn learn_me(me: &serde_json::Value) {
        let one = |p: &'_ serde_json::Value| -> Option<(String, u64)> { Some((p["email"].as_str()?.to_string(), p["avatar"].as_f64()? as u64)) };
        let lists = ["friends", "requests", "people"].iter().filter_map(|k| me[*k].as_array()).flatten();
        let all: Vec<(String, u64)> = std::iter::once(me).chain(lists).filter_map(one).collect();
        learn(all.iter().map(|(e, v)| (e.as_str(), *v)));
    }

    /// The photo's version, when this person has one.
    pub fn version(email: &str) -> Option<u64> {
        VERSIONS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&key(email)).copied()
    }
}

pub mod composer {
    /// Lower case, accents off, only [a-z0-9._-] (the web's `fold`).
    pub fn fold(s: &str) -> String {
        s.to_lowercase()
            .chars()
            .map(|c| match c {
                'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
                'é' | 'è' | 'ê' | 'ë' => 'e',
                'í' | 'ì' | 'î' | 'ï' => 'i',
                'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
                'ú' | 'ù' | 'û' | 'ü' => 'u',
                'ç' => 'c',
                'ñ' => 'n',
                c => c,
            })
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            .collect()
    }
}
