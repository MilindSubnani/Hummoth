// headphone corrections from the autoeq project: a list of every pair it measured, and a small equalizer setting for each

use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;

const RESULTS: &str = "https://raw.githubusercontent.com/jaakkopasanen/AutoEq/master/results";
const KEEP_LIST: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Headphone {
    pub name: String,
    // who measured it, and on what
    pub by: String,
    // its folder under results/, still percent encoded the way the list has it
    path: String,
}

// one result per line, "- [Name](./source/rig/Name) by source on rig", and names and paths can hold brackets of their own
fn parse_list(text: &str) -> Vec<Headphone> {
    let mut all: Vec<Headphone> = text
        .lines()
        .filter_map(|line| {
            let (name, rest) = line.strip_prefix("- [")?.split_once("](./")?;
            let (path, by) = rest.split_once(") by ")?;
            Some(Headphone { name: name.into(), by: by.trim().into(), path: path.into() })
        })
        .collect();
    all.sort_by_key(|h| h.name.to_lowercase());
    all
}

// lowercase letters and digits with single spaces between words
fn plain(text: &str) -> String {
    let spaced: String = text.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' }).collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

// every pair whose name has all the words typed, the ones starting with them first, and "wh1000" finds "WH-1000XM5" too
pub fn search<'a>(all: &'a [Headphone], query: &str) -> Vec<&'a Headphone> {
    let query = plain(query);
    let tight = query.replace(' ', "");
    let mut found: Vec<(bool, &Headphone)> = all
        .iter()
        .filter_map(|h| {
            let name = plain(&h.name);
            let joined = name.replace(' ', "");
            (query.split(' ').all(|word| name.contains(word)) || joined.contains(&tight)).then_some((!joined.starts_with(&tight), h))
        })
        .collect();
    found.sort_by_key(|(later, _)| *later);
    found.into_iter().map(|(_, h)| h).collect()
}

async fn get(http: &reqwest::Client, url: &str) -> Result<String, String> {
    let failed = |_| "Couldn't reach the headphone list. Check your connection and try again.".to_string();
    let answer = http.get(url).timeout(Duration::from_secs(20)).send().await.and_then(|r| r.error_for_status()).map_err(failed)?;
    answer.text().await.map_err(failed)
}

// the list, kept for a week so the search works offline after the first time
pub async fn list(http: &reqwest::Client, folder: &Path) -> Result<Vec<Headphone>, String> {
    let file = folder.join("headphones.md");
    let fresh = std::fs::metadata(&file).and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age < KEEP_LIST));
    let saved = || std::fs::read_to_string(&file).ok().map(|text| parse_list(&text)).filter(|all| !all.is_empty());
    if let Some(all) = fresh.then(saved).flatten() {
        return Ok(all);
    }
    match get(http, &format!("{RESULTS}/INDEX.md")).await {
        Ok(text) => {
            let _ = std::fs::create_dir_all(folder).and_then(|_| std::fs::write(&file, &text));
            Ok(parse_list(&text)).and_then(|all| if all.is_empty() { Err("The headphone list came back empty. Try again later.".into()) } else { Ok(all) })
        }
        Err(message) => saved().ok_or(message),
    }
}

// a pair's equalizer setting, as the text autoeq publishes it in
pub async fn correction(http: &reqwest::Client, headphone: &Headphone) -> Result<String, String> {
    let folder = headphone.path.rsplit('/').next().unwrap_or_default();
    let text = get(http, &format!("{RESULTS}/{}/{folder}%20ParametricEQ.txt", headphone.path)).await?;
    if text.contains("Filter 1") { Ok(text) } else { Err("There's no setting for these headphones yet.".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "# Index\n- [Sony WH-1000XM5](./oratory1990/over-ear/Sony%20WH-1000XM5) by oratory1990 on GRAS 43AG-7\n- [Moondrop (old) Chu](./crinacle/711%20in-ear/Moondrop%20(old)%20Chu) by crinacle on 711\n- [Sennheiser HD 600](./x/over-ear/Sennheiser%20HD%20600) by x\nnot one\n";

    #[test]
    fn the_list_is_read_and_searched() {
        let all = parse_list(LIST);
        assert_eq!(all.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["Moondrop (old) Chu", "Sennheiser HD 600", "Sony WH-1000XM5"]);
        assert_eq!(all[0].path, "crinacle/711%20in-ear/Moondrop%20(old)%20Chu");
        let names = |q: &str| search(&all, q).iter().map(|h| h.name.clone()).collect::<Vec<_>>();
        assert_eq!(names("wh1000"), ["Sony WH-1000XM5"]);
        assert_eq!(names("hd 600 senn"), ["Sennheiser HD 600"]);
        assert_eq!(names("").len(), 3);
        assert!(names("bose").is_empty());
    }

    #[tokio::test]
    #[ignore = "needs the internet"]
    async fn real_sites_still_have_headphone_settings() {
        let folder = std::env::temp_dir().join(format!("hummoth-headphones-{}", std::process::id()));
        let http = reqwest::Client::new();
        let all = list(&http, &folder).await.unwrap();
        println!("{} headphones", all.len());
        let text = correction(&http, search(&all, "hd 600")[0]).await.unwrap();
        println!("{text}");
        assert!(text.contains("Preamp"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
