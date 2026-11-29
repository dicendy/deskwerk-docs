//! German grammar and typography checks for runs in German (`de`, any region: craft-proof has no
//! German rules of its own yet). Cheap and rule-based, tuned to stay quiet when unsure: a missed
//! mistake costs less than a wrong mark on correct text. Messages are in German.
//!
//! - **Repeated word** (`in in`), except the ones German repeats on purpose (`, die die Stadt`,
//!   `dass sie sie mag`, `ja ja`) and a capitalized second word (a name: `die Die Zeit`).
//! - **Space before punctuation** (`Haus .`, `Wirklich ?`): German sets `, . ; : ! ?` straight
//!   after the word. Ellipses (`er sagte ... nichts`), times and numbers (`10 :30`, ` .5`),
//!   emoticons and addresses are left alone.
//! - **Capital letter at the start of a sentence** after `.` `!` `?`, knowing German
//!   abbreviations (`z. B.`, `usw.`, `bzw.`, `Nr.`), initials, ordinals and dates (`am 3. März`),
//!   Roman numerals, ellipses, dialogue (`„Kommst du?“, fragte sie`) and words with an inner
//!   capital (`iPhone`); and on the paragraph's first word when the paragraph is prose (it ends
//!   with `.` `!` `?`) and not a list item.

use deskwerk_docs_proof::{Issue, IssueKind, ProofLang, words};

/// Words German repeats on purpose: articles and relative pronouns (`die Frau, die die Stadt
/// kennt`), pronouns (`dass sie sie mag`), emphasis and interjections.
const ALLOWED_REPEATS: &[&str] = &[
    "der", "die", "das", "den", "dem", "des", "sie", "es", "er", "ihr", "was", "wer", "ja", "nein", "so", "na", "nu", "oh", "ah", "ach", "ha",
    "haha", "he", "hey", "hm", "hmm", "bla", "sehr", "ganz", "gut", "bitte", "danke", "schnell", "los", "komm", "mehr", "tschüss", "tschau", "hallo",
    "nie", "immer", "toi", "pst", "tick", "tack",
];

/// Abbreviations written with a final period after which a sentence goes on in lower case
/// (lower case, without the period).
const ABBREVIATIONS: &[&str] = &[
    "abb", "abs", "abschn", "allg", "anh", "anm", "art", "aufl", "ausg", "bd", "bde", "bearb", "beil", "bes", "betr", "bez", "bzgl", "bspw", "bsp",
    "bzw", "ca", "chr", "dgl", "di", "dipl", "do", "dr", "dt", "ebd", "eigtl", "einschl", "engl", "entspr", "erg", "etc", "ev", "evtl", "exkl", "fa",
    "ff", "fr", "frl", "frz", "geb", "gegr", "gem", "ges", "gest", "ggf", "ggfs", "griech", "hl", "hr", "hrn", "hrsg", "inkl", "insb", "ing", "jh",
    "jhd", "jhs", "jr", "jun", "kap", "kath", "kfm", "kgl", "lat", "lfd", "lt", "mag", "max", "mi", "min", "mind", "mio", "mo", "mrd", "mtl",
    "nachf", "nr", "nrn", "od", "pkt", "prof", "rd", "röm", "sa", "sek", "sen", "sog", "sr", "st", "std", "str", "stud", "tab", "tel", "tsd", "usf",
    "usw", "verf", "verh", "vers", "vgl", "vorm", "zit", "zus", "zw", "zzgl", "zt", "jan", "feb", "febr", "apr", "aug", "sep", "sept", "okt", "nov",
    "dez",
];

/// Words after which `!` or `?` doesn't end the sentence (`Ach! wie schön`).
const INTERJECTIONS: &[&str] =
    &["ach", "ah", "oh", "o", "na", "he", "hey", "tja", "ja", "nein", "hallo", "nanu", "aha", "oje", "hm", "au", "pst", "was", "wie", "bitte"];

/// Quotes and brackets that close: German `“` `‘`, Swiss and French `»` `«` either way round.
const CLOSING: [char; 10] = ['"', '\'', '“', '”', '‘', '’', '»', '«', ')', ']'];
/// Quotes, brackets and dashes that may open a sentence.
const OPENING: [char; 10] = ['"', '„', '‚', '“', '»', '«', '(', '[', '–', '—'];

fn issue(start: usize, end: usize, message: String, suggestions: Vec<String>) -> Issue {
    Issue { start, end, kind: IssueKind::Grammar, message, suggestions, lang: ProofLang::De }
}

/// Whether `lang` is German (Germany, Austria, Switzerland, Liechtenstein, any region).
pub(super) fn is_german(lang: ProofLang) -> bool {
    lang == ProofLang::De || lang.pack_locale().is_some_and(|l| l.primary() == "de")
}

/// A space German may write between a word and punctuation by mistake.
fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\u{A0}' | '\u{202F}' | '\u{2009}' | '\u{2007}')
}

/// The whitespace-delimited token around byte `i` of `text`.
fn token_at(text: &str, i: usize) -> &str {
    let start = text.get(..i).and_then(|t| t.char_indices().rev().find(|(_, c)| c.is_whitespace())).map_or(0, |(k, c)| k + c.len_utf8());
    let end = text.get(i..).and_then(|t| t.find(char::is_whitespace)).map_or(text.len(), |k| i + k);
    text.get(start..end).unwrap_or("")
}

/// Is `token` a web or e-mail address or a path, where punctuation isn't prose?
fn is_address(token: &str) -> bool {
    token.contains("://") || token.contains('@') || token.starts_with("www.") || token.contains('\\') || token.contains('/')
}

fn repeated_words(text: &str, ws: &[(usize, usize)], v: &mut Vec<Issue>) {
    for pair in ws.windows(2) {
        let [(a0, b0), (a1, b1)] = pair else { continue };
        let (Some(w0), Some(w1), Some(gap)) = (text.get(*a0..*b0), text.get(*a1..*b1), text.get(*b0..*a1)) else { continue };
        let lower = w0.to_lowercase();
        if !gap.is_empty()
            && gap.chars().all(|c| c == ' ' || is_space(c))
            && w0.chars().all(char::is_alphabetic)
            && lower == w1.to_lowercase()
            && !ALLOWED_REPEATS.contains(&lower.as_str())
            && !w1.chars().next().is_some_and(char::is_uppercase)
        {
            v.push(issue(*a0, *b1, format!("Wort doppelt: „{w1}“"), vec![w0.to_string()]));
        }
    }
}

/// `, . ; : ! ?` after a space.
fn space_before_punctuation(text: &str, v: &mut Vec<Issue>) {
    for (i, p) in text.char_indices() {
        if !matches!(p, ',' | '.' | ';' | ':' | '!' | '?') {
            continue;
        }
        let before = text.get(..i).unwrap_or("");
        let word_end = before.trim_end_matches(is_space);
        if word_end.len() == before.len() || !word_end.chars().next_back().is_some_and(|c| c.is_alphanumeric() || CLOSING.contains(&c)) {
            continue;
        }
        let after = text.get(i + p.len_utf8()..).unwrap_or("");
        let next = after.chars().next();
        // `er sagte ... nichts`: an ellipsis for left-out words takes a space before it.
        if p == '.' && next == Some('.') {
            continue;
        }
        // The mark ends the word: not `10 :30`, `.5`, `:-)` or `.de`.
        let ends = next.is_none_or(|c| c.is_whitespace() || CLOSING.contains(&c) || (p != ':' && matches!(c, '!' | '?')));
        // `www.example.de .`: a space keeps the period out of an address.
        let word = word_end.char_indices().next_back().map_or(0, |(k, _)| k);
        if !ends || is_address(token_at(text, i)) || is_address(token_at(text, word)) {
            continue;
        }
        v.push(issue(word_end.len(), i + p.len_utf8(), format!("Kein Leerzeichen vor „{p}“"), vec![p.to_string()]));
    }
}

/// Is `prev`, before a period, an abbreviation, an initial, a number or a Roman numeral (after
/// which a lower-case word doesn't start a sentence)?
fn abbreviation_or_number(prev: &str) -> bool {
    let lower = prev.to_lowercase();
    prev.chars().count() <= 1
        || prev.chars().any(|c| c.is_ascii_digit())
        || prev.chars().all(|c| matches!(c, 'I' | 'V' | 'X' | 'L' | 'C' | 'D' | 'M'))
        || ABBREVIATIONS.contains(&lower.as_str())
        // A street: `Hauptstr.`, `Bahnhofstr.`.
        || lower.ends_with("str")
}

/// Does `gap`, between the words `prev` and `next`, end a sentence: `.` `!` or `?`, then a space,
/// with only quotes and brackets around? Not an ellipsis, not after an abbreviation or a number;
/// for `!` and `?` not after an interjection nor before a closing quote (dialogue goes on).
fn ends_sentence(gap: &str, prev: &str) -> bool {
    let t = gap.trim_start_matches(|c: char| CLOSING.contains(&c));
    let Some(end) = t.chars().next() else { return false };
    if !matches!(end, '.' | '!' | '?') || t.starts_with("..") {
        return false;
    }
    if end == '.' && abbreviation_or_number(prev) {
        return false;
    }
    let exclamation = end != '.';
    if exclamation && INTERJECTIONS.contains(&prev.to_lowercase().as_str()) {
        return false;
    }
    let rest = t.trim_start_matches(['.', '!', '?']);
    if rest.starts_with(CLOSING) {
        if exclamation {
            return false;
        }
        return starts_next_sentence(rest.trim_start_matches(|c: char| CLOSING.contains(&c)));
    }
    starts_next_sentence(rest)
}

/// Is `rest` (after the final mark) a space, then nothing but opening quotes, brackets and dashes?
fn starts_next_sentence(rest: &str) -> bool {
    rest.starts_with(char::is_whitespace) && rest.trim_start().chars().all(|c| c.is_whitespace() || OPENING.contains(&c))
}

/// A lower-case word that should start with a capital: letters (and inner hyphens and
/// apostrophes) only, at least two, no capital inside (`iPhone`, `eBay`).
fn wants_capital(w: &str) -> bool {
    let mut chars = w.chars();
    chars.next().is_some_and(char::is_lowercase)
        && w.chars().count() >= 2
        && w.chars().all(|c| c.is_alphabetic() || matches!(c, '\'' | '’' | '-'))
        && !chars.any(char::is_uppercase)
}

fn capital_issue(w: &str, a: usize, b: usize) -> Issue {
    let fixed: String = w.chars().next().map(|f| f.to_uppercase().chain(w.chars().skip(1)).collect()).unwrap_or_default();
    issue(a, b, "Satzanfang großschreiben".into(), vec![fixed])
}

fn sentence_capitals(text: &str, ws: &[(usize, usize)], capital_first: bool, v: &mut Vec<Issue>) {
    // The paragraph's first word, when the paragraph is prose rather than a label or a fragment.
    if capital_first
        && text.trim_end().ends_with(['.', '!', '?'])
        && let Some(&(a, b)) = ws.first()
        && let (Some(w), Some(lead)) = (text.get(a..b), text.get(..a))
        && lead.chars().all(|c| c.is_whitespace() || OPENING.contains(&c))
        && wants_capital(w)
        && !is_address(token_at(text, a))
    {
        v.push(capital_issue(w, a, b));
    }
    for pair in ws.windows(2) {
        let [(a0, b0), (a1, b1)] = pair else { continue };
        let (Some(prev), Some(gap), Some(w)) = (text.get(*a0..*b0), text.get(*b0..*a1), text.get(*a1..*b1)) else { continue };
        if wants_capital(w) && ends_sentence(gap, prev) && !is_address(token_at(text, *a1)) && !is_address(token_at(text, *a0)) {
            v.push(capital_issue(w, *a1, *b1));
        }
    }
}

/// Grammar issues in `text` read as German, in order; `capital_first` is whether the paragraph's
/// first word must start a sentence (false for a list item). Every issue is [`ProofLang::De`];
/// the caller sets the run's own language.
pub fn check(text: &str, capital_first: bool) -> Vec<Issue> {
    let ws = words(text);
    let mut v = Vec::new();
    repeated_words(text, &ws, &mut v);
    space_before_punctuation(text, &mut v);
    sentence_capitals(text, &ws, capital_first, &mut v);
    v.sort_by_key(|i| (i.start, i.end));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<(String, String)> {
        check(text, true).into_iter().map(|i| (text[i.start..i.end].to_string(), i.suggestions.join("|"))).collect()
    }

    fn quiet(text: &str) {
        assert_eq!(found(text), Vec::<(String, String)>::new(), "{text}");
    }

    fn one(text: &str, flagged: &str, fix: &str) {
        assert_eq!(found(text), [(flagged.to_string(), fix.to_string())], "{text}");
    }

    #[test]
    fn repeated_words_are_flagged() {
        one("Wir fahren in in die Stadt.", "in in", "in");
        one("Das ist ist gut.", "ist ist", "ist");
        assert!(check("Er kam kam.", true).iter().all(|i| i.message.contains("doppelt") && i.kind == IssueKind::Grammar));
    }

    #[test]
    fn deliberate_repetitions_stay_quiet() {
        quiet("Die Frau, die die Stadt kennt, kommt.");
        quiet("Ich weiß, dass das das Beste ist.");
        quiet("Sie sagt, dass sie sie mag.");
        quiet("Ja ja, schon gut.");
        quiet("Er liest die Die Zeit.");
        quiet("Wir, wir allein.");
    }

    #[test]
    fn a_space_before_punctuation_is_flagged() {
        one("Das ist ein Haus .", " .", ".");
        one("Wirklich ?", " ?", "?");
        one("Äpfel , Birnen und Pflaumen.", " ,", ",");
        one("Achtung : Stufe.", " :", ":");
        one("Was ?!", " ?", "?");
        one("Das „Haus“ .", " .", ".");
        assert!(check("Haus .", true).iter().all(|i| i.message == "Kein Leerzeichen vor „.“"));
    }

    #[test]
    fn spaces_that_belong_stay_quiet() {
        quiet("Er sagte ... nichts.");
        quiet("Um 10 :30 Uhr.");
        quiet("Das kostet ,50 Euro.");
        quiet("Toll :-) wirklich.");
        quiet("Siehe www.example.de .");
        quiet(" .");
        quiet("Ende.");
    }

    #[test]
    fn sentence_capitals_are_flagged() {
        one("Es regnet. wir bleiben zu Hause.", "wir", "Wir");
        one("Kommst du? ich warte.", "ich", "Ich");
        one("Das war schön! morgen wieder.", "morgen", "Morgen");
        one("Er kam. „wir gehen“, sagte er.", "wir", "Wir");
        one("über den Berg geht es.", "über", "Über");
        assert!(check("Gut. jetzt.", true).iter().all(|i| i.message == "Satzanfang großschreiben"));
    }

    #[test]
    fn sentence_capitals_stay_quiet() {
        quiet("Das gilt z. B. für alle.");
        quiet("Das gilt z.B. für alle.");
        quiet("Äpfel, Birnen usw. sind gesund.");
        quiet("Wir treffen uns am 3. März in Bonn.");
        quiet("Das ist Ludwig XIV. gewesen.");
        quiet("Er kam ... und ging.");
        quiet("„Kommst du?“, fragte sie.");
        quiet("„Kommst du?“ fragte sie.");
        quiet("Ach! wie schön.");
        quiet("Ich kaufe ein neues Handy. iPhone oder nicht?");
        quiet("Siehe S. 12 und Abs. drei.");
        quiet("Prof. Dr. med. Weber kommt.");
        quiet("Er wohnt in der Hauptstr. neben dem Park.");
        // A paragraph that isn't prose, and a list item.
        quiet("ja");
        quiet("siehe oben");
        assert!(check("über den Berg geht es.", false).is_empty());
    }

    /// Proper German text, with umlauts, ß and quotes, has no marks at all.
    #[test]
    fn correct_text_stays_quiet() {
        quiet(
            "Die Straße führt über die Brücke. Dort steht ein großes, altes Haus! Wer wohnt darin? „Niemand“, sagt der Nachbar. \
             Am 1. Mai, d. h. am Feiertag, ist es geschlossen; danach öffnet es wieder: täglich ab 9 Uhr.",
        );
        quiet("Grüezi! Die Strasse ist gesperrt, bitte nehmen Sie den Bus.");
    }

    #[test]
    fn hostile_input_never_panics() {
        for t in ["", " ", ".", " .", "..", "a .", "\u{1} .", "ä ä", "\u{301} .", "« »", "„", "x\u{A0}?", "?!?!", "\u{202F}!", "z. b. c. d."] {
            let _ = check(t, true);
            let _ = check(t, false);
        }
        let long = "das das . ".repeat(5000);
        assert!(!check(&long, true).is_empty());
    }
}
