//! Element-dependent values in CSS Values 5, section 9. Each random
//! function gets a stable sample in [0, 1). The key, not the range or
//! number of choices, determines which functions share a sample.
use super::{arguments, number_f64, substitute_value, unbrace, FunctionEvaluation, Token, Vars};
use crate::values::{components, is_ident};

#[derive(Clone, Copy)]
enum Key<'a> {
    Auto,
    Named(Option<&'a str>, bool),
    Fixed(f64),
}

fn key(tokens: &[Token]) -> Option<Key<'_>> {
    let parts = components(tokens);
    match parts.as_slice() {
        [one] if is_ident(one, "auto") => Some(Key::Auto),
        [fixed, value] if is_ident(fixed, "fixed") => {
            let r = number_f64(value)?;
            if matches!(value, [Token::Number(..)]) && !(0.0..=1.0).contains(&r) {
                return None;
            }
            Some(Key::Fixed(r.clamp(0.0, f64::from_bits(1.0_f64.to_bits() - 1))))
        }
        [_] | [_, _] => {
            let (mut name, mut scoped) = (None, false);
            for part in parts {
                let [Token::Ident(word)] = part else { return None };
                if word.starts_with("--") && name.is_none() {
                    name = Some(word.as_str());
                } else if word.eq_ignore_ascii_case("element-scoped") && !scoped {
                    scoped = true;
                } else {
                    return None;
                }
            }
            Some(Key::Named(name, scoped))
        }
        _ => None,
    }
}

impl<'a> FunctionEvaluation<'a> {
    fn sample(self, key: Key, index: usize) -> f64 {
        let element = (self.site.node, self.pseudo);
        match key {
            Key::Fixed(value) => value,
            Key::Auto => self.site.doc.style_sample((element, self.property, self.path, index)),
            Key::Named(name, scoped) => self.site.doc.style_sample((name, scoped.then_some(element))),
        }
    }

    /// The unchosen items are never substituted. In particular a missing
    /// variable there cannot invalidate the selected item.
    pub(in crate::cascade) fn random_item(self, args: &[Token], vars: &'a Vars, depth: u32, index: usize) -> Option<Vec<Token>> {
        let options = arguments(args);
        let [sharing, choices @ ..] = options.as_slice() else { return None };
        if choices.is_empty() { return None; }
        let sharing = substitute_value(unbrace(sharing), vars, depth + 1, Some(self.child(index)))?;
        let r = self.sample(key(&sharing)?, index);
        let i = (r * choices.len() as f64) as usize;
        let option = *choices.get(i.min(choices.len() - 1))?;
        substitute_value(unbrace(option), vars, depth + 1, Some(self.child(index).child(i + 1)))
    }
}
