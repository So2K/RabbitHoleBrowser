//! Keep attribute data usable as CSS text without allowing a URL to be
//! sourced from it (CSS Values 5, "Limitations and security"). Custom
//! properties carry this provenance independently of their token text.
use rabbithole_css::Token;
use std::cell::Cell;

rabbithole_tls::thread_local! {
    // All evaluations, including nested function frames, are synchronous.
    // A counter lets nested substitutions observe the same read without
    // clearing a caller's flag or retaining any attribute data.
    static READS: Cell<u64> = Cell::new(0);
}

pub(super) fn note() {
    READS.with(|n| n.set(n.get().wrapping_add(1)));
}

#[derive(Clone, Copy)]
pub(super) struct Reads(u64);

impl Reads {
    pub(super) fn start() -> Self {
        Self(READS.with(Cell::get))
    }

    pub(super) fn changed(self) -> bool {
        READS.with(Cell::get) != self.0
    }
}

/// Retain the outermost open resource and image functions. A value
/// spliced in one piece can end a function, open another or supply just a
/// quoted image source. Visit the output once even with many substitutions.
#[derive(Default)]
pub(super) struct UrlContext {
    depth: usize,
    resource: usize,
    image: usize,
}

impl UrlContext {
    pub(super) fn append(&mut self, tokens: &[Token], from_attr: bool) -> bool {
        if from_attr && self.resource != 0 { return false; }
        for token in tokens {
            match token {
                Token::Url(_) | Token::BadUrl if from_attr => return false,
                Token::String(_) if from_attr && self.image != 0 => return false,
                Token::Function(name) => {
                    self.depth += 1;
                    if name.eq_ignore_ascii_case("url") || name.eq_ignore_ascii_case("src") {
                        if from_attr { return false; }
                        if self.resource == 0 { self.resource = self.depth; }
                    } else if self.image == 0 && ["image", "image-set", "-webkit-image-set"].iter().any(|k| name.eq_ignore_ascii_case(k)) {
                        self.image = self.depth;
                    }
                }
                Token::OpenParen => self.depth += 1,
                Token::CloseParen => {
                    if self.resource == self.depth { self.resource = 0; }
                    if self.image == self.depth { self.image = 0; }
                    self.depth = self.depth.saturating_sub(1);
                }
                _ => {}
            }
        }
        true
    }
}

pub(super) fn has_url(tokens: &[Token]) -> bool {
    !UrlContext::default().append(tokens, true)
}
