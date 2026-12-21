//! What Typst Universe has: its index read as the templates this Typst can
//! install, and searched.
//!
//! The index is one JSON file of every version of every package, a few
//! megabytes. The caller fetches it ([`INDEX`]), with the HTTP client it
//! has, as [`crate::install`] is given its downloader; nothing here reaches
//! the network.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use serde::Deserialize;
use typst::syntax::package::{PackageVersion, VersionBound};

use crate::templates::Spec;

/// Where the index is.
pub const INDEX: &str = "https://packages.typst.org/preview/index.json";

/// A template on Typst Universe, at the newest version this Typst sets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    pub spec: Spec,
    pub description: String,
    pub authors: Vec<String>,
    /// Universe's own categories: `paper`, `thesis`, `cv`.
    pub categories: Vec<String>,
    /// What it is searched by, in lowercase: all of the above, and its
    /// keywords.
    text: String,
}

/// The templates in the index `json`, by name: each package with a starter
/// to adapt ([`crate::adapt`]), once, at its newest version that does not
/// ask for a newer Typst than this.
pub fn templates(json: &[u8]) -> Result<Vec<Listing>> {
    #[derive(Deserialize)]
    struct Package {
        name: String,
        version: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        authors: Vec<String>,
        #[serde(default)]
        categories: Vec<String>,
        #[serde(default)]
        keywords: Vec<String>,
        #[serde(default)]
        compiler: Option<String>,
        #[serde(default)]
        template: Option<serde::de::IgnoredAny>,
    }
    let packages: Vec<serde_json::Value> =
        serde_json::from_slice(json).context("Typst Universe's index does not parse")?;
    let current = PackageVersion::compiler();
    let mut newest: BTreeMap<String, Listing> = BTreeMap::new();
    for p in packages {
        // One entry that is not as they are is one template fewer.
        let Ok(p) = serde_json::from_value::<Package>(p) else {
            continue;
        };
        let namespace = crate::install::UNIVERSE;
        let Some(spec) = Spec::parse(&format!("@{namespace}/{}:{}", p.name, p.version)) else {
            continue;
        };
        let sets = p.compiler.as_deref().is_none_or(|c| {
            c.parse::<VersionBound>()
                .is_ok_and(|b| current.matches_ge(&b))
        });
        if p.template.is_none()
            || !sets
            || newest
                .get(&p.name)
                .is_some_and(|l| l.spec.version >= spec.version)
        {
            continue;
        }
        let description = p.description.unwrap_or_default();
        let authors: Vec<String> = p
            .authors
            .iter()
            // `Name <https://…>`: the name.
            .map(|a| a.split('<').next().unwrap_or_default().trim().to_owned())
            .filter(|a| !a.is_empty())
            .collect();
        let text = [
            p.name.clone(),
            p.name.replace('-', " "),
            description.clone(),
            authors.join(" "),
            p.categories.join(" "),
            p.keywords.join(" "),
        ]
        .join("\n")
        .to_lowercase();
        newest.insert(
            p.name,
            Listing {
                spec,
                description,
                authors,
                categories: p.categories,
                text,
            },
        );
    }
    Ok(newest.into_values().collect())
}

/// The listings that have every word of `query`, the likeliest first: named
/// so, then with a name that starts so, then with the words in the name,
/// then the rest, each by name. Every listing, for no words.
pub fn search<'a>(listings: &'a [Listing], query: &str) -> Vec<&'a Listing> {
    let query = query.trim().to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    let name = words.join("-");
    let mut found: Vec<(u8, &Listing)> = listings
        .iter()
        .filter(|l| words.iter().all(|w| l.text.contains(w)))
        .map(|l| {
            let own = l.spec.name.to_lowercase();
            let rank = if own == name {
                0
            } else if own.starts_with(&name) {
                1
            } else if words.iter().all(|w| own.contains(w)) {
                2
            } else {
                3
            };
            (rank, l)
        })
        .collect();
    // Stable, so each rank keeps the order of the names.
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, l)| l).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &str = r#"[
        {"name": "charged-ieee", "version": "0.1.10", "description": "An IEEE-style paper",
         "authors": ["Typst GmbH <https://typst.app>"], "categories": ["paper"],
         "compiler": "0.12.0", "template": {"path": "t", "entrypoint": "main.typ"}},
        {"name": "charged-ieee", "version": "0.1.9", "template": {"path": "t", "entrypoint": "main.typ"}},
        {"name": "charged-ieee", "version": "9.0.0", "compiler": "99.0.0",
         "template": {"path": "t", "entrypoint": "main.typ"}},
        {"name": "modern-mla", "version": "0.1.0", "description": "For essays", "keywords": ["IEEE"],
         "template": {"path": "t", "entrypoint": "main.typ"}},
        {"name": "ieee", "version": "1.0.0", "template": {"path": "t", "entrypoint": "main.typ"}},
        {"name": "a-library", "version": "1.0.0", "description": "ieee"},
        {"name": 7}
    ]"#;

    #[test]
    fn a_template_is_listed_once_at_the_newest_version_that_sets() {
        let all = templates(JSON.as_bytes()).unwrap();
        let specs: Vec<String> = all.iter().map(|l| l.spec.to_string()).collect();
        assert_eq!(
            specs,
            [
                "@preview/charged-ieee:0.1.10",
                "@preview/ieee:1.0.0",
                "@preview/modern-mla:0.1.0"
            ]
        );
        assert_eq!(all[0].authors, ["Typst GmbH"]);
        assert!(templates(b"<html>").is_err());
    }

    #[test]
    fn a_search_finds_every_word_and_ranks_the_name_first() {
        let all = templates(JSON.as_bytes()).unwrap();
        let names = |q: &str| -> Vec<String> {
            search(&all, q)
                .iter()
                .map(|l| l.spec.name.clone())
                .collect()
        };
        assert_eq!(names("IEEE"), ["ieee", "charged-ieee", "modern-mla"]);
        assert_eq!(names("charged ieee"), ["charged-ieee"]);
        assert_eq!(names("paper typst"), ["charged-ieee"]);
        assert_eq!(names(" ").len(), 3);
        assert!(names("nonesuch").is_empty());
    }
}
