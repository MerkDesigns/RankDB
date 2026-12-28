//! What switching the Battle.net account (battlenet/) needs from the database: the accounts'
//! emails, and the password if Battle.net asks for one. Neither is ever given to the page.

use super::*;
use crate::battlenet::{Password, Switcher};
use std::sync::Arc;

impl Database {
    /// `None` if there is none saved, or if credentials have been locked since the switch.
    pub(crate) fn password_for_login(&self, account_id: i64) -> Result<Option<Password>, String> {
        let connection = self.lock()?;
        if self.secrets.require_unlocked().is_err() {
            return Ok(None);
        }
        Ok(read_secret(self, &connection, account_id, SecretField::Password)?.map(Password::new))
    }

    fn accounts_with_email(&self, matches: impl Fn(&str) -> bool) -> Result<Vec<i64>, String> {
        let connection = self.lock()?;
        self.secrets.require_unlocked()?;
        let mut statement = connection
            .prepare("SELECT account_id FROM credentials WHERE email IS NOT NULL ORDER BY account_id")
            .map_err(to_message)?;
        let ids = statement.query_map([], |row| row.get(0)).map_err(to_message)?.collect::<Result<Vec<i64>, _>>().map_err(to_message)?;
        let mut found = Vec::new();
        for id in ids {
            if read_secret(self, &connection, id, SecretField::Email)?.is_some_and(|email| matches(&email)) {
                found.push(id);
            }
        }
        Ok(found)
    }
}

/// The accounts with the email Battle.net signs in to: normally one, none if it isn't in RankDB.
/// `None` while credentials are locked, when that can't be told.
#[tauri::command]
pub async fn battlenet_accounts(database: State<'_, Database>, switcher: State<'_, Arc<Switcher>>) -> Result<Option<Vec<i64>>, String> {
    if database.secrets.require_unlocked().is_err() {
        return Ok(None);
    }
    database.accounts_with_email(switcher.is_current()?).map(Some)
}

/// Takes the account's email for a switch and cancels the one before. The rest (`run_switch`,
/// `finish_switch`) doesn't go through the frontend's command queue, because it waits for Battle.net.
#[tauri::command]
pub async fn prepare_switch(database: State<'_, Database>, switcher: State<'_, Arc<Switcher>>, account_id: i64) -> Result<u64, String> {
    let connection = database.lock()?;
    require_account(&connection, account_id)?;
    let email = read_secret(&database, &connection, account_id, SecretField::Email)?
        .ok_or_else(|| crate::text::text("errors.db.emailMissing").to_string())?;
    Ok(switcher.prepare(account_id, email))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_accounts_by_email_and_reads_only_the_asked_password() {
        let dir = std::env::temp_dir().join(format!("rankdb-switching-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let database = open_at(&dir).unwrap();
        {
            let connection = database.lock().unwrap();
            for (id, email, password) in [(1, "me+1@x.com", Some("one")), (2, "me+2@x.com", Some("two")), (3, "me+3@x.com", None)] {
                connection.execute("INSERT INTO accounts (id, name, sort_key) VALUES (?1, ?2, ?1)", params![id, format!("Name#{id}")]).unwrap();
                let seal = |value: &str, field| database.secrets.seal(value, &binding_for(id, field)).unwrap();
                connection
                    .execute(
                        "INSERT INTO credentials (account_id, email, password) VALUES (?1, ?2, ?3)",
                        params![id, seal(email, SecretField::Email), password.map(|p| seal(p, SecretField::Password))],
                    )
                    .unwrap();
            }
        }
        assert_eq!(database.accounts_with_email(|email| email == "me+2@x.com").unwrap(), [2]);
        assert!(database.accounts_with_email(|_| false).unwrap().is_empty());
        assert_eq!(database.password_for_login(2).unwrap().as_ref().map(|p| p.as_str()), Some("two"));
        assert!(database.password_for_login(3).unwrap().is_none());
        drop(database);
        let _ = fs::remove_dir_all(&dir);
    }
}
