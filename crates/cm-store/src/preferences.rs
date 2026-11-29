use cm_model::Preferences;
use rusqlite::Connection;
use serde_json::{Map, Value};

use crate::Store;
use crate::error::StoreError;

impl Store {
    /// Stored preferences over the defaults. A stored value that no longer fits is skipped
    /// with a warning, so one bad entry never hides the others.
    pub fn load_preferences(&self) -> Result<Preferences, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT key, value FROM preferences ORDER BY key")?;
        let rows: Vec<(String, String)> = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let mut merged = defaults()?;
        for (key, text) in rows {
            let value: Value = match serde_json::from_str(&text) {
                Ok(value) => value,
                Err(error) => {
                    tracing::warn!(%key, %error, "ignoring an unreadable preference");
                    continue;
                }
            };
            let mut candidate = merged.clone();
            candidate.insert(key.clone(), value);
            match serde_json::from_value::<Preferences>(Value::Object(candidate.clone())) {
                Ok(preferences) if preferences.validate().is_ok() => merged = candidate,
                Ok(_) => tracing::warn!(%key, "ignoring an out-of-range preference"),
                Err(error) => tracing::warn!(%key, %error, "ignoring an invalid preference"),
            }
        }
        serde_json::from_value(Value::Object(merged)).map_err(StoreError::Encode)
    }

    /// Stores every preference, one row per top-level key.
    pub fn save_preferences(&mut self, preferences: &Preferences) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        save(&tx, preferences)?;
        tx.commit()?;
        Ok(())
    }
}

/// Top-level keys `Preferences` leaves out while they hold their default; a save without one
/// forgets what an earlier save stored for it.
// chat:
const OMITTED_WHILE_DEFAULT: &[&str] = &["chatEngine"];

pub(crate) fn save(conn: &Connection, preferences: &Preferences) -> Result<(), StoreError> {
    let Value::Object(fields) = serde_json::to_value(preferences).map_err(StoreError::Encode)?
    else {
        return Err(StoreError::Corrupt("preferences"));
    };
    let mut forget = conn.prepare("DELETE FROM preferences WHERE key = ?1")?;
    for key in OMITTED_WHILE_DEFAULT {
        if !fields.contains_key(*key) {
            forget.execute([key])?;
        }
    }
    let mut statement = conn.prepare(
        "INSERT INTO preferences (key, value) VALUES (?1, ?2) \
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
    )?;
    for (key, value) in fields {
        statement.execute([key, value.to_string()])?;
    }
    Ok(())
}

fn defaults() -> Result<Map<String, Value>, StoreError> {
    match serde_json::to_value(Preferences::default()).map_err(StoreError::Encode)? {
        Value::Object(fields) => Ok(fields),
        _ => Err(StoreError::Corrupt("preferences")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_stored_values_that_no_longer_fit() {
        let store = Store::open_in_memory().unwrap();
        store
            .conn
            .execute_batch(
                r#"INSERT INTO preferences VALUES
                     ('idleStopMinutes', '"soon"'),
                     ('menuBar', 'false'),
                     ('terminal', '{"fontSize": 500}'),
                     ('language', 'not json'),
                     ('removedSetting', '1');"#,
            )
            .unwrap();
        let preferences = store.load_preferences().unwrap();
        assert_eq!(preferences.idle_stop_minutes, 30);
        assert!(!preferences.menu_bar);
        assert_eq!(preferences.terminal.font_size, 12);
        assert_eq!(preferences.language, cm_model::LanguagePreference::System);
    }

    // chat:
    #[test]
    fn going_back_to_the_default_engine_forgets_the_choice() {
        use cm_model::ChatEnginePreference;

        let mut store = Store::open_in_memory().unwrap();
        let chosen = Preferences {
            chat_engine: ChatEnginePreference::Daemon,
            ..Preferences::default()
        };
        store.save_preferences(&chosen).unwrap();
        assert_eq!(
            store.load_preferences().unwrap().chat_engine,
            ChatEnginePreference::Daemon
        );
        store.save_preferences(&Preferences::default()).unwrap();
        assert_eq!(
            store.load_preferences().unwrap().chat_engine,
            ChatEnginePreference::Auto
        );
        let rows: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM preferences WHERE key = 'chatEngine'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(rows, 0, "auto stays out of the saved form");
    }

    #[test]
    fn every_key_left_out_while_default_is_one_preferences_has() {
        let chosen = Preferences {
            chat_engine: cm_model::ChatEnginePreference::App,
            ..Preferences::default()
        };
        let Value::Object(fields) = serde_json::to_value(chosen).unwrap() else {
            panic!("preferences are an object");
        };
        for key in OMITTED_WHILE_DEFAULT {
            assert!(fields.contains_key(*key), "{key}");
        }
    }
}
