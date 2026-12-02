//! The name an organisation or a project has in an address:
//! `tramed.app/<organisation>/<project>` (decision 0010).
//!
//! It is worked out from the name people gave: lower case, letters and
//! digits, one hyphen where anything else was. "Café du Coin" is
//! `cafe-du-coin`. Two names that read the same in an address are the same
//! name: that is what makes an address lead to one place.
//!
//! This lives with the wire types because the server and the app must
//! agree on it: the app shows the address a name will get before asking.

/// The longest address name.
pub const MAX_LENGTH: usize = 40;

/// First words of a path that are not an organisation: the API, the app's
/// own pages and files, and names kept for pages to come.
const NOT_AN_ORGANISATION: [&str; 30] = [
    "about",
    "account",
    "admin",
    "api",
    "app",
    "assets",
    "blog",
    "docs",
    "help",
    "invite",
    "join",
    "legal",
    "login",
    "logout",
    "new",
    "organisations",
    "organizations",
    "pricing",
    "privacy",
    "projects",
    "sample",
    "security",
    "settings",
    "sign-in",
    "sign-out",
    "signup",
    "status",
    "terms",
    "tramed",
    "v1",
];

/// Second words of a path that are not a project: the organisation's own
/// pages.
const NOT_A_PROJECT: [&str; 4] = ["new", "people", "projects", "settings"];

/// Why a name cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unusable {
    /// Nothing of it can go in an address: it has no letter or digit.
    NothingToKeep,
    /// Its address would be longer than [`MAX_LENGTH`].
    TooLong,
    /// Its address is a word Tramed keeps for itself.
    Reserved,
}

impl std::fmt::Display for Unusable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NothingToKeep => write!(f, "a name needs at least one letter or digit"),
            Self::TooLong => write!(f, "this name is too long for an address"),
            Self::Reserved => write!(f, "this name is kept for Tramed's own pages"),
        }
    }
}

/// The address name of an organisation called `name`.
pub fn of_organisation(name: &str) -> Result<String, Unusable> {
    usable(name, &NOT_AN_ORGANISATION)
}

/// The address name of a project called `name`.
pub fn of_project(name: &str) -> Result<String, Unusable> {
    usable(name, &NOT_A_PROJECT)
}

fn usable(name: &str, reserved: &[&str]) -> Result<String, Unusable> {
    let address = plain(name);
    if address.is_empty() {
        Err(Unusable::NothingToKeep)
    } else if address.len() > MAX_LENGTH {
        Err(Unusable::TooLong)
    } else if reserved.contains(&address.as_str()) {
        Err(Unusable::Reserved)
    } else {
        Ok(address)
    }
}

/// `name` as it reads in an address, without checking it can be used.
/// Empty when nothing of it can be kept.
pub fn plain(name: &str) -> String {
    let mut address = String::new();
    let mut gap = false;
    for character in name.chars().flat_map(char::to_lowercase) {
        let kept = unaccented(character);
        if kept.is_empty() {
            gap = !address.is_empty();
            continue;
        }
        if gap {
            address.push('-');
            gap = false;
        }
        address.push_str(kept);
    }
    address
}

/// The ASCII letters or digit a lower-case character reads as, or nothing.
/// Covers the accented letters of Western and Central European languages;
/// any other character separates words.
fn unaccented(character: char) -> &'static str {
    const PLAIN: &str = "abcdefghijklmnopqrstuvwxyz0123456789";
    if let Some(at) = PLAIN.find(character) {
        return &PLAIN[at..=at];
    }
    match character {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'ç' | 'ć' | 'č' => "c",
        'ď' | 'đ' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
        'ğ' => "g",
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => "i",
        'ł' | 'ľ' => "l",
        'ñ' | 'ń' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
        'ř' => "r",
        'ś' | 'š' | 'ş' => "s",
        'ť' | 'ţ' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' | 'ų' => "u",
        'ý' | 'ÿ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'æ' => "ae",
        'œ' => "oe",
        'ß' => "ss",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_reads_in_an_address_as_lower_case_words_joined_by_hyphens() {
        for (name, address) in [
            ("Engines", "engines"),
            ("Café du Coin", "cafe-du-coin"),
            ("  Acme,  Inc.  ", "acme-inc"),
            ("ÉCOLE N°5", "ecole-n-5"),
            ("web_app/v2", "web-app-v2"),
            ("Straße & Œuvre", "strasse-oeuvre"),
            ("a--b", "a-b"),
            ("-x-", "x"),
        ] {
            assert_eq!(plain(name), address, "{name}");
            assert_eq!(of_project(name).as_deref(), Ok(address), "{name}");
        }
    }

    #[test]
    fn two_names_that_read_the_same_have_the_same_address() {
        assert_eq!(of_organisation("Acme Inc"), of_organisation("acme-inc"));
        assert_eq!(of_organisation("ACME, inc."), of_organisation("Acme Inc"));
    }

    #[test]
    fn a_name_with_nothing_to_keep_or_too_long_is_refused() {
        assert_eq!(of_organisation("  "), Err(Unusable::NothingToKeep));
        assert_eq!(of_project("!!! ???"), Err(Unusable::NothingToKeep));
        assert_eq!(of_project("日本"), Err(Unusable::NothingToKeep));
        assert!(of_project(&"a".repeat(MAX_LENGTH)).is_ok());
        assert_eq!(
            of_project(&"a".repeat(MAX_LENGTH + 1)),
            Err(Unusable::TooLong)
        );
    }

    #[test]
    fn the_words_tramed_keeps_are_refused_where_they_would_be_mistaken() {
        for name in ["v1", "Assets", "LOGIN", "sample", "Sign in", "Projects"] {
            assert_eq!(of_organisation(name), Err(Unusable::Reserved), "{name}");
        }
        for name in ["People", "settings", "new"] {
            assert_eq!(of_project(name), Err(Unusable::Reserved), "{name}");
        }
        // A project is behind its organisation: it can be called anything
        // an organisation cannot.
        assert_eq!(of_project("login").as_deref(), Ok("login"));
        assert_eq!(of_project("v1").as_deref(), Ok("v1"));
        // And a file of the site always has a dot, which no address has.
        assert_eq!(plain("index.html"), "index-html");
    }

    #[test]
    fn the_lists_of_kept_words_are_themselves_addresses() {
        for word in NOT_AN_ORGANISATION.iter().chain(&NOT_A_PROJECT) {
            assert_eq!(&plain(word), word);
        }
    }
}
