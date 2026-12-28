use crate::{Installation, case_folding::FULL_FOLD};
use strsim::osa_distance;

fn fold(value: &str) -> String {
    if value.is_ascii() {
        return value.to_ascii_lowercase();
    }
    let mut folded = String::with_capacity(value.len());
    for ch in value.chars() {
        if ch.is_ascii() {
            folded.push(ch.to_ascii_lowercase());
        } else if let Ok(index) = FULL_FOLD.binary_search_by_key(&ch, |&(code, _)| code) {
            folded.push_str(FULL_FOLD[index].1);
        } else {
            folded.push(ch);
        }
    }
    folded
}

fn separator(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '-' | '_' | '.')
}

fn compact(value: &str) -> String {
    value.chars().filter(|ch| !separator(*ch)).collect()
}

fn without_bin(value: &str) -> &str {
    ["-bin", "_bin", ".bin"]
        .into_iter()
        .find_map(|suffix| value.strip_suffix(suffix).filter(|base| !base.is_empty()))
        .unwrap_or(value)
}

fn aliases(item: &Installation) -> Vec<String> {
    let mut aliases = Vec::new();
    for name in [&item.name, &item.id] {
        let base = name.trim_end_matches("-bin");
        let words: Vec<_> = base
            .split(separator)
            .filter(|word| !word.is_empty())
            .collect();
        if words.len() >= 2 && (name != &item.id || !name.contains('.')) {
            let (last, first) = words.split_last().expect("at least two words");
            let initials: String = words
                .iter()
                .filter_map(|word| word.chars().next())
                .collect();
            let short: String = first
                .iter()
                .filter_map(|word| word.chars().next())
                .collect();
            aliases.push(initials);
            aliases.push(format!("{short}{last}"));
        }
    }
    if let Some((_, tail)) = item.id.rsplit_once('.') {
        aliases.push(tail.into());
    }
    aliases
}

pub fn find<'a>(query: &str, inventory: &'a [Installation]) -> Vec<&'a Installation> {
    let query = fold(query.trim());
    let compact_query = compact(without_bin(&query));
    if compact_query.is_empty() {
        return Vec::new();
    }

    let mut strong = Vec::new();
    let mut candidates = Vec::with_capacity(inventory.len());
    for item in inventory {
        let names: Vec<_> = std::iter::once(&item.id)
            .chain(std::iter::once(&item.name))
            .chain(&item.names)
            .map(|name| fold(name))
            .collect();
        let short: Vec<_> = names
            .iter()
            .map(|name| compact(without_bin(name)))
            .collect();
        let aliases: Vec<_> = aliases(item)
            .iter()
            .map(|name| compact(&fold(name)))
            .collect();
        let rank = if names.contains(&query) {
            Some(0)
        } else if short.contains(&compact_query) {
            Some(1)
        } else if names.iter().any(|name| name.starts_with(&query))
            || short.iter().any(|name| name.starts_with(&compact_query))
            || aliases.contains(&compact_query)
        {
            Some(2)
        } else {
            None
        };
        if let Some(rank) = rank {
            strong.push((rank, item));
        } else {
            candidates.push((item, short, aliases));
        }
    }

    if !strong.is_empty() {
        strong.sort_by_key(|&(rank, _)| rank);
        return strong.into_iter().map(|(_, item)| item).collect();
    }

    let length = compact_query.chars().count();
    let threshold = match length {
        0..=2 => return Vec::new(),
        3..=7 => 1,
        _ => 2,
    };
    let mut close: Vec<_> = candidates
        .into_iter()
        .filter_map(|(item, names, aliases)| {
            let distance = names
                .iter()
                .chain(&aliases)
                .filter(|name| name.chars().count().abs_diff(length) <= threshold)
                .map(|name| osa_distance(&compact_query, name))
                .min()?;
            (distance <= threshold).then_some((distance, item))
        })
        .collect();
    close.sort_by_key(|&(distance, _)| distance);
    close.into_iter().take(12).map(|(_, item)| item).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_full_case_fold_handles_expansion_and_final_sigma() {
        assert_eq!(fold("Straße"), fold("STRASSE"));
        assert_eq!(fold("ΟΣ"), fold("ος"));
        assert_eq!(fold("İ"), "i\u{307}");
        assert_ne!(fold("I"), fold("ı"));
    }
}
