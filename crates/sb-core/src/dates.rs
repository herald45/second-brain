//! Deterministic resolution of date phrases ("next Thursday", "before Sunday",
//! "2026-11-12", "Nov 20", "in 3 days"). Used directly for checkbox tasks and
//! as hints in LLM prompts so the model never has to do calendar arithmetic.
//!
//! Conventions: a bare/“next”/“by”/“on” weekday is its next occurrence after
//! today; “before X” means the day before X; “last X” is the previous one.
//!
//! French is understood too, whatever the configured language (notes often mix
//! both): “demain”, “jeudi prochain”, “samedi dernier”, “avant dimanche”,
//! “d'ici vendredi”, “dans 3 jours”, “la semaine prochaine”, “le 12 janvier”,
//! “1er mars”. Same conventions: “jeudi prochain” is the next Thursday to come
//! and “avant X” the day before X.

use chrono::{Datelike, Duration, NaiveDate, Weekday};

#[derive(Debug, Clone, PartialEq)]
pub struct DateMatch {
    pub phrase: String,
    pub date: NaiveDate,
    /// Byte range of the phrase (including a leading preposition) in the text.
    pub start: usize,
    pub end: usize,
}

struct Tok<'a> {
    s: &'a str,
    lower: String,
    start: usize,
    end: usize,
}

fn tokenize(text: &str) -> Vec<Tok<'_>> {
    let mut out = vec![];
    let mut start = None;
    for (i, c) in text.char_indices().chain(std::iter::once((text.len(), ' '))) {
        let is_word = c.is_alphanumeric() || c == '-';
        match (start, is_word) {
            (None, true) => start = Some(i),
            (Some(s), false) => {
                let w = text[s..i].trim_end_matches('-');
                if !w.is_empty() {
                    out.push(Tok { s: w, lower: w.to_lowercase(), start: s, end: s + w.len() });
                }
                start = None;
            }
            _ => {}
        }
    }
    out
}

fn weekday(w: &str, original: &str, has_prefix: bool) -> Option<Weekday> {
    let full = match w {
        "monday" => Some(Weekday::Mon),
        "tuesday" => Some(Weekday::Tue),
        "wednesday" => Some(Weekday::Wed),
        "thursday" => Some(Weekday::Thu),
        "friday" => Some(Weekday::Fri),
        "saturday" => Some(Weekday::Sat),
        "sunday" => Some(Weekday::Sun),
        "lundi" => Some(Weekday::Mon),
        "mardi" => Some(Weekday::Tue),
        "mercredi" => Some(Weekday::Wed),
        "jeudi" => Some(Weekday::Thu),
        "vendredi" => Some(Weekday::Fri),
        "samedi" => Some(Weekday::Sat),
        "dimanche" => Some(Weekday::Sun),
        _ => None,
    };
    if full.is_some() {
        return full;
    }
    // Abbreviations collide with words ("sat", "sun", "wed"): require a
    // capital letter or a preceding preposition.
    let capital = original.chars().next().is_some_and(|c| c.is_uppercase());
    if !(capital || has_prefix) {
        return None;
    }
    match w {
        "mon" => Some(Weekday::Mon),
        "tue" | "tues" => Some(Weekday::Tue),
        "wed" => Some(Weekday::Wed),
        "thu" | "thur" | "thurs" => Some(Weekday::Thu),
        "fri" => Some(Weekday::Fri),
        "sat" => Some(Weekday::Sat),
        "sun" => Some(Weekday::Sun),
        _ => None,
    }
}

fn month(w: &str) -> Option<u32> {
    month_en(w).or_else(|| month_fr(w))
}

/// French month names, with or without accents, and their usual abbreviations.
/// Bare abbreviations that are also words ("mar", "mai" is a full name) are left out.
fn month_fr(w: &str) -> Option<u32> {
    Some(match w {
        "janvier" | "janv" => 1,
        "février" | "fevrier" | "févr" | "fevr" | "fév" | "fev" => 2,
        "mars" => 3,
        "avril" | "avr" => 4,
        "mai" => 5,
        "juin" => 6,
        "juillet" | "juil" => 7,
        "août" | "aout" => 8,
        "septembre" => 9,
        "octobre" => 10,
        "novembre" => 11,
        "décembre" | "decembre" | "déc" => 12,
        _ => return None,
    })
}

fn month_en(w: &str) -> Option<u32> {
    const M: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    if w.len() < 3 {
        return None;
    }
    let idx = M.iter().position(|m| w.starts_with(m))?;
    const FULL: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    // accept "nov", "novem", "november", "sept" - but not random words like "mayor"
    if FULL[idx].starts_with(w) || w == "sept" { Some(idx as u32 + 1) } else { None }
}

fn day_number(w: &str) -> Option<u32> {
    let digits = w
        .trim_end_matches("st")
        .trim_end_matches("nd")
        .trim_end_matches("rd")
        .trim_end_matches("th")
        .trim_end_matches("er"); // "1er"
    let n: u32 = digits.parse().ok()?;
    (1..=31).contains(&n).then_some(n)
}

fn small_number(w: &str) -> Option<i64> {
    if let Ok(n) = w.parse::<i64>() {
        return (0..=365).contains(&n).then_some(n);
    }
    const WORDS: [&str; 11] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"];
    const MOTS: [&str; 11] = ["zéro", "un", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf", "dix"];
    WORDS.iter().chain(MOTS.iter()).position(|x| *x == w).map(|i| (i % 11) as i64).or(match w {
        "a" | "an" | "une" => Some(1),
        "couple" => Some(2),
        "quinze" => Some(15),
        _ => None,
    })
}

fn next_weekday(today: NaiveDate, wd: Weekday) -> NaiveDate {
    let diff = (wd.num_days_from_monday() as i64 - today.weekday().num_days_from_monday() as i64 + 7) % 7;
    today + Duration::days(if diff == 0 { 7 } else { diff })
}

fn prev_weekday(today: NaiveDate, wd: Weekday) -> NaiveDate {
    let diff = (today.weekday().num_days_from_monday() as i64 - wd.num_days_from_monday() as i64 + 7) % 7;
    today - Duration::days(if diff == 0 { 7 } else { diff })
}

fn month_day(today: NaiveDate, m: u32, d: u32, year: Option<i32>) -> Option<NaiveDate> {
    if let Some(y) = year {
        return NaiveDate::from_ymd_opt(y, m, d);
    }
    let this = NaiveDate::from_ymd_opt(today.year(), m, d)?;
    // Dates more than ~2 months in the past are assumed to mean next year.
    if this < today - Duration::days(60) { NaiveDate::from_ymd_opt(today.year() + 1, m, d) } else { Some(this) }
}

const PREFIXES: &[&str] =
    &["by", "before", "on", "until", "till", "due", "next", "this", "coming", "last", "in", "for"];

/// "12 January", "20th of Nov 2027", "12 janvier", "1er mars 2027" starting at token `j`.
fn day_month_at(toks: &[Tok<'_>], j: usize, today: NaiveDate) -> Option<(NaiveDate, usize)> {
    let d = day_number(&toks.get(j)?.lower)?;
    let k = if toks.get(j + 1).is_some_and(|t| t.lower == "of") { j + 2 } else { j + 1 };
    let m = month(&toks.get(k)?.lower)?;
    let year = toks.get(k + 1).and_then(|t| t.lower.parse::<i32>().ok()).filter(|y| (2000..2100).contains(y));
    let date = month_day(today, m, d, year)?;
    Some((date, if year.is_some() { k + 1 } else { k }))
}

/// French words before a date phrase starting at token `i`: an article ("le",
/// "la", "ce", "cette") and/or a preposition ("avant", "pour", "dès", "d'ici",
/// "jusqu'à"). Returns the first token of the whole phrase and whether it means
/// "the day before" (“avant”).
fn fr_prefix(toks: &[Tok<'_>], i: usize) -> Option<(usize, bool)> {
    let at = |k: usize| toks.get(k).map(|t| t.lower.as_str());
    let mut j = i;
    let mut before = false;
    if j >= 1 && matches!(at(j - 1), Some("le" | "la" | "ce" | "cette" | "au")) {
        j -= 1;
    }
    if j >= 1 && at(j - 1) == Some("avant") {
        j -= 1;
        before = true;
    } else if j >= 1 && matches!(at(j - 1), Some("pour" | "dès" | "jusqu")) {
        j -= 1;
    } else if j >= 2 && matches!((at(j - 2), at(j - 1)), (Some("d"), Some("ici")) | (Some("jusqu"), Some("à"))) {
        // "d'ici", "jusqu'à": the apostrophe splits them into two tokens
        j -= 2;
    }
    (j < i).then_some((j, before))
}

pub fn find_dates(text: &str, today: NaiveDate) -> Vec<DateMatch> {
    let toks = tokenize(text);
    let mut out = vec![];
    let mut i = 0;
    while i < toks.len() {
        let w = toks[i].lower.as_str();
        let prev = i.checked_sub(1).map(|p| toks[p].lower.as_str());
        let has_prefix = prev.is_some_and(|p| PREFIXES.contains(&p));
        let next = toks.get(i + 1).map(|t| t.lower.as_str());
        let mut hit: Option<(NaiveDate, usize)> = None; // (date, last token index)
        // First token of the date itself, before any preposition ("après demain").
        let mut anchor = i;
        let end_of_week = || if today.weekday() == Weekday::Sun { today } else { next_weekday(today, Weekday::Sun) };

        if let Ok(d) = NaiveDate::parse_from_str(w, "%Y-%m-%d") {
            hit = Some((d, i));
        } else if w == "today" || w == "tonight" {
            hit = Some((today, i));
        } else if w == "aujourd" && next == Some("hui") {
            hit = Some((today, i + 1));
        } else if w == "soir" && prev == Some("ce") {
            hit = Some((today, i));
        } else if w == "tomorrow" {
            hit = Some((today + Duration::days(1), i));
        } else if w == "demain" && prev == Some("après") {
            hit = Some((today + Duration::days(2), i));
            anchor = i - 1;
        } else if w == "demain" {
            hit = Some((today + Duration::days(1), i));
        } else if w == "après-demain" {
            hit = Some((today + Duration::days(2), i));
        } else if w == "yesterday" || w == "hier" {
            hit = Some((today - Duration::days(1), i));
        } else if w == "avant-hier" {
            hit = Some((today - Duration::days(2), i));
        } else if let Some(wd) = weekday(w, toks[i].s, has_prefix) {
            hit = Some(if let Some(explicit) = day_month_at(&toks, i + 1, today) {
                // "Friday 20 November", "lundi 12 janvier": the date wins.
                explicit
            } else if matches!(next, Some("prochain" | "prochaine")) {
                (next_weekday(today, wd), i + 1)
            } else if matches!(next, Some("dernier" | "dernière")) {
                (prev_weekday(today, wd), i + 1)
            } else if prev == Some("last") {
                (prev_weekday(today, wd), i)
            } else if matches!(prev, Some("this" | "ce")) && today.weekday() == wd {
                (today, i)
            } else {
                (next_weekday(today, wd), i)
            });
        } else if w == "week" && matches!(prev, Some("next")) {
            hit = Some((next_weekday(today, Weekday::Mon), i));
        } else if w == "semaine" && matches!(next, Some("prochaine")) {
            hit = Some((next_weekday(today, Weekday::Mon), i + 1));
        } else if w == "semaine" && matches!(prev, Some("prochaine")) {
            hit = Some((next_weekday(today, Weekday::Mon), i));
            anchor = i - 1;
        } else if matches!(w, "weekend" | "week-end") && matches!(prev, Some("this" | "next" | "the" | "ce" | "le")) {
            hit = Some((if today.weekday() == Weekday::Sat { today } else { next_weekday(today, Weekday::Sat) }, i));
        } else if w == "end" && next == Some("of") {
            let j = if toks.get(i + 2).is_some_and(|t| t.lower == "the") { i + 3 } else { i + 2 };
            if toks.get(j).is_some_and(|t| t.lower == "week") {
                hit = Some((end_of_week(), j));
            }
        } else if w == "fin" && matches!(next, Some("de" | "du")) {
            // "fin de semaine", "fin de la semaine"
            let j = if toks.get(i + 2).is_some_and(|t| t.lower == "la") { i + 3 } else { i + 2 };
            if toks.get(j).is_some_and(|t| t.lower == "semaine") {
                hit = Some((end_of_week(), j));
            }
        } else if w == "in" || w == "dans" {
            let mut j = i + 1;
            if toks.get(j).is_some_and(|t| t.lower == "a") && toks.get(j + 1).is_some_and(|t| t.lower == "couple") {
                j += 1;
            }
            if let Some(n) = toks.get(j).and_then(|t| small_number(&t.lower)) {
                let k = if toks.get(j + 1).is_some_and(|t| t.lower == "of") { j + 2 } else { j + 1 };
                match toks.get(k).map(|t| t.lower.as_str()) {
                    Some("day" | "days" | "jour" | "jours") => hit = Some((today + Duration::days(n), k)),
                    Some("week" | "weeks" | "semaine" | "semaines") => hit = Some((today + Duration::days(7 * n), k)),
                    _ => {}
                }
            }
        } else if let Some(m) = month(w) {
            // "Nov 20", "November 20th", "Nov 20 2027"
            if let Some(d) = toks.get(i + 1).and_then(|t| day_number(&t.lower)) {
                let year =
                    toks.get(i + 2).and_then(|t| t.lower.parse::<i32>().ok()).filter(|y| (2000..2100).contains(y));
                if let Some(date) = month_day(today, m, d, year) {
                    hit = Some((date, if year.is_some() { i + 2 } else { i + 1 }));
                }
            }
        } else if let Some(h) = day_month_at(&toks, i, today) {
            // "20 November", "20th Nov", "12 janvier", "1er mars"
            hit = Some(h);
        }

        if let Some((mut date, last)) = hit {
            let mut first = anchor;
            let relative = matches!(w, "in" | "dans" | "end" | "fin");
            if !relative && has_prefix && prev != Some("for") {
                first = i - 1;
                if prev == Some("before") {
                    date -= Duration::days(1);
                }
                // "by next Friday", "before this Sunday"
                if matches!(prev, Some("next") | Some("this") | Some("coming"))
                    && i >= 2
                    && ["by", "before", "on", "until", "till", "due"].contains(&toks[i - 2].lower.as_str())
                {
                    first = i - 2;
                    if toks[i - 2].lower == "before" {
                        date -= Duration::days(1);
                    }
                }
            } else if !matches!(w, "in" | "dans")
                && let Some((f, before)) = fr_prefix(&toks, anchor)
            {
                first = f;
                if before {
                    date -= Duration::days(1);
                }
            }
            let (start, end) = (toks[first].start, toks[last].end);
            out.push(DateMatch { phrase: text[start..end].to_string(), date, start, end });
            i = last + 1;
        } else {
            i += 1;
        }
    }
    out
}

/// "Thu 2026-11-12" style label.
pub fn label(d: NaiveDate) -> String {
    d.format("%a %Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 11, 7).unwrap() // Saturday
    }
    fn first(t: &str) -> NaiveDate {
        find_dates(t, today())[0].date
    }

    #[test]
    fn weekdays() {
        assert_eq!(first("exam next Thursday"), NaiveDate::from_ymd_opt(2026, 11, 12).unwrap());
        assert_eq!(first("by Sunday"), NaiveDate::from_ymd_opt(2026, 11, 8).unwrap());
        assert_eq!(first("before Sunday"), today());
        assert_eq!(first("on Saturday"), NaiveDate::from_ymd_opt(2026, 11, 14).unwrap());
        assert_eq!(first("this Saturday"), today());
        assert_eq!(first("last Monday"), NaiveDate::from_ymd_opt(2026, 11, 2).unwrap());
        assert_eq!(first("before next Friday"), NaiveDate::from_ymd_opt(2026, 11, 12).unwrap());
    }

    #[test]
    fn misc() {
        assert_eq!(first("tomorrow"), NaiveDate::from_ymd_opt(2026, 11, 8).unwrap());
        assert_eq!(first("due:2026-12-01"), NaiveDate::from_ymd_opt(2026, 12, 1).unwrap());
        assert_eq!(first("in 3 days"), NaiveDate::from_ymd_opt(2026, 11, 10).unwrap());
        assert_eq!(first("in two weeks"), NaiveDate::from_ymd_opt(2026, 11, 21).unwrap());
        assert_eq!(first("next week"), NaiveDate::from_ymd_opt(2026, 11, 9).unwrap());
        assert_eq!(first("Nov 20"), NaiveDate::from_ymd_opt(2026, 11, 20).unwrap());
        assert_eq!(first("on 3rd of January"), NaiveDate::from_ymd_opt(2027, 1, 3).unwrap());
        assert_eq!(first("end of the week"), NaiveDate::from_ymd_opt(2026, 11, 8).unwrap());
    }

    #[test]
    fn no_false_positives() {
        assert!(find_dates("I sat in the sun and may go", today()).is_empty());
        assert!(find_dates("the mayor marched", today()).is_empty());
    }

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    #[test]
    fn francais_mots_simples() {
        assert_eq!(first("demain"), d(11, 8));
        assert_eq!(first("après-demain"), d(11, 9));
        assert_eq!(first("après demain"), d(11, 9));
        assert_eq!(first("aujourd'hui"), today());
        assert_eq!(first("aujourd’hui"), today());
        assert_eq!(first("ce soir"), today());
        assert_eq!(first("hier"), d(11, 6));
        assert_eq!(first("avant-hier"), d(11, 5));
    }

    #[test]
    fn francais_jours() {
        assert_eq!(first("examen jeudi prochain"), d(11, 12));
        assert_eq!(first("examen jeudi"), d(11, 12));
        assert_eq!(first("Jeudi"), d(11, 12));
        assert_eq!(first("samedi prochain"), d(11, 14));
        assert_eq!(first("samedi dernier"), d(10, 31));
        assert_eq!(first("ce samedi"), today());
        assert_eq!(first("avant dimanche"), today());
        assert_eq!(first("d'ici vendredi"), d(11, 13));
        assert_eq!(first("jusqu'à mardi"), d(11, 10));
        assert_eq!(first("pour lundi"), d(11, 9));
        assert_eq!(first("lundi 12 janvier"), NaiveDate::from_ymd_opt(2027, 1, 12).unwrap());
    }

    #[test]
    fn francais_relatif() {
        assert_eq!(first("dans 3 jours"), d(11, 10));
        assert_eq!(first("dans deux semaines"), d(11, 21));
        assert_eq!(first("dans une semaine"), d(11, 14));
        assert_eq!(first("dans quinze jours"), d(11, 22));
        assert_eq!(first("la semaine prochaine"), d(11, 9));
        assert_eq!(first("la prochaine semaine"), d(11, 9));
        assert_eq!(first("ce week-end"), today());
        assert_eq!(first("fin de semaine"), d(11, 8));
        assert_eq!(first("d'ici la fin de la semaine"), d(11, 8));
    }

    #[test]
    fn francais_dates() {
        assert_eq!(first("le 12 janvier"), NaiveDate::from_ymd_opt(2027, 1, 12).unwrap());
        assert_eq!(first("1er décembre"), d(12, 1));
        assert_eq!(first("le 3 fevrier 2027"), NaiveDate::from_ymd_opt(2027, 2, 3).unwrap());
        assert_eq!(first("15 août"), NaiveDate::from_ymd_opt(2027, 8, 15).unwrap());
        assert_eq!(first("avant le 20 novembre"), d(11, 19));
        assert_eq!(first("jusqu'au 25 novembre"), d(11, 25));
    }

    #[test]
    fn francais_pas_de_faux_positifs() {
        assert!(find_dates("Sam regarde Mars dans la voiture", today()).is_empty());
        assert!(find_dates("le soir je lis, un mai fleuri", today()).is_empty());
        assert!(find_dates("sept personnes, dans deux heures", today()).is_empty());
    }

    #[test]
    fn francais_etendue() {
        let m = &find_dates("rendre le rapport d'ici vendredi !", today())[0];
        assert_eq!(m.phrase, "d'ici vendredi");
        let m = &find_dates("réviser avant le 20 novembre", today())[0];
        assert_eq!(m.phrase, "avant le 20 novembre");
        let m = &find_dates("oral jeudi prochain", today())[0];
        assert_eq!(m.phrase, "jeudi prochain");
        let m = &find_dates("partiel la semaine prochaine", today())[0];
        assert_eq!(m.phrase, "la semaine prochaine");
    }

    #[test]
    fn phrase_span() {
        let m = &find_dates("finish prototype before Sunday!", today())[0];
        assert_eq!(m.phrase, "before Sunday");
    }

    #[test]
    fn french() {
        assert_eq!(first("appeler Sam demain"), NaiveDate::from_ymd_opt(2026, 11, 8).unwrap());
        assert_eq!(first("rendre le rapport aujourd'hui"), today());
        assert_eq!(first("après-demain"), NaiveDate::from_ymd_opt(2026, 11, 9).unwrap());
        assert_eq!(first("pour vendredi"), NaiveDate::from_ymd_opt(2026, 11, 13).unwrap());
        assert_eq!(first("avant dimanche"), today());
        assert_eq!(first("dans 3 jours"), NaiveDate::from_ymd_opt(2026, 11, 10).unwrap());
        assert_eq!(first("dans deux semaines"), NaiveDate::from_ymd_opt(2026, 11, 21).unwrap());
        assert_eq!(first("le 20 novembre"), NaiveDate::from_ymd_opt(2026, 11, 20).unwrap());
        assert_eq!(first("1er décembre"), NaiveDate::from_ymd_opt(2026, 12, 1).unwrap());
        let m = &find_dates("payer le loyer avant vendredi", today())[0];
        assert_eq!(m.phrase, "avant vendredi");
    }
}
