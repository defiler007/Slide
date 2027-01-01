// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Under which account Slide runs: who someone is in a project.

use std::sync::OnceLock;

/// Windows account (`DOMAIN\user`) or local user name.
///
/// Windows says which one it is. The environment says it too, but anyone can write there whom they
/// want to be.
#[must_use]
pub fn account_name() -> String {
    static ACCOUNT: OnceLock<String> = OnceLock::new();
    ACCOUNT
        .get_or_init(|| match signed_in() {
            Some(account) => as_written(account, from_environment()),
            None => from_environment(),
        })
        .clone()
}

/// The account that Windows runs this program under.
#[cfg(windows)]
fn signed_in() -> Option<String> {
    use windows::Win32::Security::Authentication::Identity::{GetUserNameExW, NameSamCompatible};
    use windows::core::PWSTR;

    // A domain's name and a user's are far shorter than this together.
    let mut name = [0u16; 1024];
    let mut len = name.len() as u32;
    // SAFETY: `name` is a valid out buffer of `len` characters; `len` is a valid in-out pointer.
    let told = unsafe {
        GetUserNameExW(
            NameSamCompatible,
            Some(PWSTR(name.as_mut_ptr())),
            &raw mut len,
        )
    };
    let name = name.get(..usize::try_from(len).ok()?)?;
    (told && !name.is_empty()).then(|| String::from_utf16_lossy(name))
}

#[cfg(not(windows))]
const fn signed_in() -> Option<String> {
    None
}

fn from_environment() -> String {
    let user = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "user".into());
    match std::env::var("USERDOMAIN") {
        Ok(domain) if !domain.is_empty() => format!("{domain}\\{user}"),
        _ => user,
    }
}

/// `account`, in the capitals of `written` if that is the same one: projects have it like that.
fn as_written(account: String, written: String) -> String {
    if account.to_lowercase() == written.to_lowercase() {
        written
    } else {
        account
    }
}

#[cfg(test)]
mod tests {
    use super::as_written;

    #[test]
    fn only_the_capitals_come_from_the_environment() {
        let account = || r"OFFICE\Ιωάννα".to_owned();
        assert_eq!(
            as_written(account(), r"Office\ιωάννα".into()),
            r"Office\ιωάννα"
        );
        assert_eq!(as_written(account(), r"OFFICE\partner".into()), account());
    }
}
