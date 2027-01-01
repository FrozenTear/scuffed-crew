//! The GitHub Releases query behind [`crate::update::check_for_update`],
//! with a check that could not run told apart from "no newer version", so
//! Check now never reports "No newer version found" when it was offline or
//! refused.

use std::time::Duration;

use crate::update::{
    REPO, UpdateChannel, UpdateInfo, current_version, installed_update_channel, release_tag,
    select_newer_release_on,
};

/// The check did not get a release list: offline, a timeout, or an answer
/// that is not one (a GitHub rate limit or error).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckFailed;

/// Releases per page of GitHub's list, the most it gives.
const PAGE_SIZE: usize = 100;

/// Most pages one check reads. bootstrap.sh stops at the same number.
const MAX_PAGES: u32 = 5;

/// `Ok(Some)` when a newer release is out, `Ok(None)` when this install is
/// current or its version cannot be read (nothing to compare with).
///
/// The site's releases share this list, so the newest tracker release can sit
/// past the first page. A player who skipped several releases still gets those
/// bodies for the in-app notes. The bundled changelog covers anything the
/// response leaves out.
pub async fn check() -> Result<Option<UpdateInfo>, CheckFailed> {
    let Some(current) = current_version() else {
        return Ok(None);
    };
    let client = reqwest::Client::builder()
        .user_agent("scuffed-stat-tracker-gui")
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|_| CheckFailed)?;
    newest_in_pages(installed_update_channel(&current), &current, |page| {
        let request = client
            .get(format!(
                "https://api.github.com/repos/{REPO}/releases?per_page={PAGE_SIZE}&page={page}"
            ))
            .header("Accept", "application/vnd.github+json");
        async move {
            request
                .send()
                .await
                .map_err(|_| CheckFailed)?
                .json()
                .await
                .map_err(|_| CheckFailed)
        }
    })
    .await
}

/// Reads pages, newest first, until one holds the installed release, comes
/// back short, or [`MAX_PAGES`] were read. When a later page fails, an update
/// already found still counts; with none found the check did not finish.
async fn newest_in_pages<F>(
    channel: UpdateChannel,
    current: &str,
    fetch: impl Fn(u32) -> F,
) -> Result<Option<UpdateInfo>, CheckFailed>
where
    F: Future<Output = Result<Vec<serde_json::Value>, CheckFailed>>,
{
    let installed = release_tag(current);
    let mut releases = Vec::new();
    for page in 1..=MAX_PAGES {
        let Ok(batch) = fetch(page).await else {
            return select_newer_release_on(channel, current, &releases)
                .map(Some)
                .ok_or(CheckFailed);
        };
        let last = batch.len() < PAGE_SIZE
            || batch
                .iter()
                .any(|release| release["tag_name"].as_str() == Some(installed.as_str()));
        releases.extend(batch);
        if last {
            break;
        }
    }
    Ok(select_newer_release_on(channel, current, &releases))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use serde_json::{Value, json};

    use super::*;

    /// A full page of site releases, with `tags` in place of the first ones.
    fn full_page(page: u32, tags: &[&str]) -> Vec<Value> {
        (0..PAGE_SIZE)
            .map(|i| match tags.get(i) {
                Some(tag) => json!({ "tag_name": tag }),
                None => json!({ "tag_name": format!("site-{page}-{i}") }),
            })
            .collect()
    }

    /// Runs a check from 0.8.0 over `pages` (`None` fails); also returns how
    /// many pages were asked for.
    async fn run(pages: &[Option<Vec<Value>>]) -> (Result<Option<String>, CheckFailed>, u32) {
        let asked = Cell::new(0);
        let found = newest_in_pages(UpdateChannel::Stable, "0.8.0", |page| {
            asked.set(page);
            std::future::ready(pages[page as usize - 1].clone().ok_or(CheckFailed))
        })
        .await;
        (found.map(|info| info.map(|i| i.latest)), asked.get())
    }

    #[tokio::test]
    async fn an_update_past_the_first_hundred_releases_is_found() {
        let pages = [
            Some(full_page(1, &[])),
            Some(vec![
                json!({ "tag_name": "stat-tracker-v0.9.0" }),
                json!({ "tag_name": "stat-tracker-v0.8.0" }),
            ]),
        ];
        assert_eq!(run(&pages).await, (Ok(Some("0.9.0".into())), 2));
    }

    #[tokio::test]
    async fn reading_stops_at_the_installed_release_and_at_the_page_limit() {
        let first = [Some(full_page(
            1,
            &["stat-tracker-v0.9.0", "stat-tracker-v0.8.0"],
        ))];
        assert_eq!(run(&first).await, (Ok(Some("0.9.0".into())), 1));

        let endless: Vec<_> = (1..=9).map(|page| Some(full_page(page, &[]))).collect();
        assert_eq!(run(&endless).await, (Ok(None), MAX_PAGES));
    }

    #[tokio::test]
    async fn a_failed_later_page_is_not_reported_as_no_update() {
        assert_eq!(run(&[None]).await, (Err(CheckFailed), 1));
        let nothing_yet = [Some(full_page(1, &[])), None];
        assert_eq!(run(&nothing_yet).await, (Err(CheckFailed), 2));
        let found = [Some(full_page(1, &["stat-tracker-v0.9.0"])), None];
        assert_eq!(run(&found).await, (Ok(Some("0.9.0".into())), 2));
    }
}
