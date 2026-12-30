//! Built-ins are public. User dictionaries live in the selected server's profile.
use super::{
    Error, Result,
    access::{Context, Profile},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::LazyLock};

const BUILTINS: [(&str, &str, [&str; 6]); 3] = [
    (
        "en",
        include_str!("../../../../../app/locales/en.json"),
        [
            "Dashboard",
            "Users & access",
            "Maintenance",
            "Help",
            "Password",
            "Sign out",
        ],
    ),
    (
        "ru",
        include_str!("../../../../../app/locales/ru.json"),
        [
            "Обзор",
            "Пользователи и доступ",
            "Обслуживание",
            "Помощь",
            "Пароль",
            "Выйти",
        ],
    ),
    (
        "zh",
        include_str!("../../../../../app/locales/zh.json"),
        ["控制台", "用户和权限", "维护", "帮助", "密码", "退出"],
    ),
];
const LABELS: [&str; 6] = [
    "dashboard",
    "users",
    "maintenance",
    "help",
    "password",
    "logout",
];

static DICTIONARIES: LazyLock<BTreeMap<&str, Value>> = LazyLock::new(|| {
    BUILTINS
        .into_iter()
        .map(|(code, text, labels)| {
            let mut dict: Value = serde_json::from_str(text).expect("bundled locale");
            dict["refactored"] = json!(LABELS.into_iter().zip(labels).collect::<BTreeMap<_, _>>());
            (code, dict)
        })
        .collect()
});

pub fn public(code: &str) -> Result<Value> {
    if code == "list" {
        return Ok(Value::Array(
            DICTIONARIES
                .iter()
                .map(|(code, dict)| json!({"code":code,"name":dict["_lang_name"],"builtin":true}))
                .collect(),
        ));
    }
    let key = if code == "template" { "en" } else { code };
    DICTIONARIES
        .get(key)
        .cloned()
        .ok_or(Error(404, "Unknown language"))
}

fn valid(value: &Value, depth: u8) -> bool {
    match value {
        Value::String(s) => s.len() <= 4096 && !s.contains('\0'),
        Value::Object(map) if depth < 8 => map.iter().all(|(k, v)| {
            !k.is_empty()
                && k.len() <= 128
                && !k.chars().any(char::is_control)
                && valid(v, depth + 1)
        }),
        _ => false,
    }
}

fn short(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|s| !s.trim().is_empty() && s.len() <= 96 && !s.chars().any(char::is_control))
}

impl Profile {
    // Send only the translated navigation labels with snapshots, never a full dictionary.
    pub fn languages(&self) -> Value {
        let mut result = json!({});
        let mut insert = |code: &str, dict: &Value| {
            let labels = LABELS
                .iter()
                .filter_map(|k| dict["refactored"][k].as_str().map(|v| (*k, v)))
                .collect::<BTreeMap<_, _>>();
            result[code] = json!({"name":dict["_lang_name"],"labels":labels});
        };
        for (code, dict) in DICTIONARIES.iter() {
            insert(code, dict);
        }
        for (code, dict) in &self.locales {
            insert(code, dict);
        }
        result
    }

    pub fn language(&self, code: &str) -> Result<Value> {
        self.locales
            .get(code)
            .cloned()
            .or_else(|| DICTIONARIES.get(code).cloned())
            .ok_or(Error(404, "Unknown language"))
    }

    pub fn upload(&mut self, ctx: &Context) -> Result<Value> {
        let code = ctx.text("code");
        let dict = &ctx.data["dictionary"];
        let mut parts = code.split('-');
        let first = parts.next().unwrap_or_default();
        if !(2..=3).contains(&first.len())
            || !first.bytes().all(|b| b.is_ascii_lowercase())
            || code.len() > 24
            || parts.any(|p| {
                p.is_empty()
                    || p.len() > 8
                    || !p
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            })
            || DICTIONARIES.contains_key(code)
            || (!self.locales.contains_key(code) && self.locales.len() >= 12)
            || serde_json::to_vec(dict)?.len() > 65536
            || !valid(dict, 0)
            || !short(&dict["_lang_name"])
            || (!dict["refactored"].is_null() && !dict["refactored"].is_object())
            || LABELS
                .iter()
                .any(|k| !dict["refactored"][k].is_null() && !short(&dict["refactored"][k]))
        {
            return Err(Error::invalid("Invalid or protected language"));
        }
        self.locales.insert(code.into(), dict.clone());
        Ok(json!({"uploaded":code}))
    }
}
