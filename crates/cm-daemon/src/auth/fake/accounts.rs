//! Registered accounts (design §3.5): the ids of the person's accounts and their names.

use uuid::Uuid;

use super::failure::Failure;
use super::state::{Account, State};
use crate::auth::wire::{AccountList, ServerAccount};

const MAX_NAME: usize = 128;

pub(super) fn list(state: &State, user_id: &str) -> AccountList {
    let accounts = state
        .user(user_id)
        .map(|user| user.accounts.as_slice())
        .unwrap_or_default()
        .iter()
        .map(server_account)
        .collect();
    AccountList { accounts }
}

/// Registers `id`; an id the user already has is answered as it is.
pub(super) fn register(
    state: &mut State,
    user_id: &str,
    id: &str,
    name: &str,
) -> Result<ServerAccount, Failure> {
    check_id(id)?;
    let name = checked_name(name)?;
    if let Some(index) = position(state, user_id, id) {
        return Ok(account_at(state, user_id, index));
    }
    if owned_by_someone_else(state, user_id, id) {
        return Err(taken());
    }
    let created_at = state.now();
    let user = state.user_mut(user_id).expect("callers pass known users");
    user.accounts.push(Account {
        id: id.to_owned(),
        name: name.to_owned(),
        created_at,
    });
    let index = user.accounts.len() - 1;
    Ok(account_at(state, user_id, index))
}

pub(super) fn rename(
    state: &mut State,
    user_id: &str,
    id: &str,
    name: &str,
) -> Result<ServerAccount, Failure> {
    let name = checked_name(name)?;
    let index = position(state, user_id, id).ok_or_else(unknown)?;
    if let Some(user) = state.user_mut(user_id) {
        user.accounts[index].name = name.to_owned();
    }
    Ok(account_at(state, user_id, index))
}

pub(super) fn remove(state: &mut State, user_id: &str, id: &str) -> Result<(), Failure> {
    let index = position(state, user_id, id).ok_or_else(unknown)?;
    if let Some(user) = state.user_mut(user_id) {
        user.accounts.remove(index);
    }
    Ok(())
}

fn position(state: &State, user_id: &str, id: &str) -> Option<usize> {
    state
        .user(user_id)?
        .accounts
        .iter()
        .position(|account| account.id == id)
}

fn owned_by_someone_else(state: &State, user_id: &str, id: &str) -> bool {
    state
        .users
        .iter()
        .any(|user| user.id != user_id && user.accounts.iter().any(|account| account.id == id))
}

fn account_at(state: &State, user_id: &str, index: usize) -> ServerAccount {
    server_account(&state.user(user_id).expect("the user exists").accounts[index])
}

fn server_account(account: &Account) -> ServerAccount {
    ServerAccount {
        id: account.id.clone(),
        name: account.name.clone(),
        created_at: Some(account.created_at),
    }
}

fn check_id(id: &str) -> Result<(), Failure> {
    Uuid::parse_str(id)
        .map(|_| ())
        .map_err(|_| Failure::invalid("account ids are UUIDs"))
}

fn checked_name(name: &str) -> Result<&str, Failure> {
    let name = name.trim();
    let length = name.chars().count();
    if length == 0 || length > MAX_NAME || name.chars().any(char::is_control) {
        return Err(Failure::invalid(
            "the account name must be 1 to 128 characters",
        ));
    }
    Ok(name)
}

fn unknown() -> Failure {
    Failure::new("account_unknown", "no such account")
}

fn taken() -> Failure {
    Failure::invalid("the account id belongs to someone else")
        .with_status(hyper::StatusCode::CONFLICT)
}
