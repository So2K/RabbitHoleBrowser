//! Element-dependent values in CSS Values 5, section 9. Each random
//! function gets a stable sample in [0, 1). The key, not the range or
//! number of choices, determines which functions share a sample.
use super::{arguments, number_f64, substitute_value, unbrace, FunctionEvaluation, Token, Vars};
use crate::color_calc::{self, Calc, Ty};
use crate::specified_math::{property_expect, Expect};
use crate::values::{components, is_ident};
use rabbithole_css::function::{function_contents, trim};
use std::borrow::Cow;

pub(in crate::cascade) fn has_numeric(tokens: &[Token]) -> bool {
    tokens.iter().any(|t| matches!(t, Token::Function(f) if f.eq_ignore_ascii_case("random")))
}

#[derive(Clone, Copy)]
enum Scope<'a> {
    Property,
    Index,
    Explicit(&'a str),
}

#[derive(Clone, Copy)]
enum Key<'a> {
    Named(Option<&'a str>, bool, Option<Scope<'a>>),
    Fixed(f64),
}

const AUTO: Key<'static> = Key::Named(None, true, Some(Scope::Index));

fn key(tokens: &[Token]) -> Option<Key<'_>> {
    let parts = components(tokens);
    match parts.as_slice() {
        [one] if is_ident(one, "auto") => Some(AUTO),
        [fixed, value] if is_ident(fixed, "fixed") => {
            let r = number_f64(value)?;
            if matches!(value, [Token::Number(..)]) && !(0.0..=1.0).contains(&r) {
                return None;
            }
            Some(Key::Fixed(r.clamp(0.0, f64::from_bits(1.0_f64.to_bits() - 1))))
        }
        [_] | [_, _] | [_, _, _] => {
            let (mut name, mut scoped, mut property) = (None, false, None);
            for part in parts {
                let [Token::Ident(word)] = part else { return None };
                if word.starts_with("--") && name.is_none() {
                    name = Some(word.as_str());
                } else if word.eq_ignore_ascii_case("element-scoped") && !scoped {
                    scoped = true;
                } else if property.is_none() {
                    property = Some(if word.eq_ignore_ascii_case("property-scoped") {
                        Scope::Property
                    } else if word.eq_ignore_ascii_case("property-index-scoped") {
                        Scope::Index
                    } else if word.starts_with("ua-") {
                        Scope::Explicit(word)
                    } else {
                        return None;
                    });
                } else {
                    return None;
                }
            }
            Some(Key::Named(name, scoped, property))
        }
        _ => None,
    }
}

fn property_key<'a>(scope: Scope<'a>, property: &str, index: usize) -> Cow<'a, str> {
    let name = rabbithole_css::legacy_alias(property).unwrap_or(property);
    match scope {
        Scope::Property => Cow::Owned(format!("ua-{name}")),
        Scope::Index => Cow::Owned(format!("ua-{name}-{}", index + 1)),
        Scope::Explicit(s) => Cow::Borrowed(s),
    }
}

struct Range<'a> {
    key: Key<'a>,
    terms: Vec<Calc>,
    ty: Ty,
}

// Only a relative colour can give meaning to a channel identifier.
// The receiving colour function validates its own set of channels.
fn color_channels(tokens: &[Token]) -> &'static [&'static str] {
    if tokens.iter().any(|t| matches!(t, Token::Ident(n) if n.eq_ignore_ascii_case("from"))) {
        &["r", "g", "b", "h", "s", "l", "w", "a", "c", "x", "y", "z", "alpha"]
    } else {
        &[]
    }
}

fn range<'a>(args: &'a [Token], expect: Expect, channels: &[&str]) -> Option<Range<'a>> {
    let args = arguments(args);
    let first = *args.first()?;
    let (key, values) = match key(first) {
        Some(k) => (k, &args[1..]),
        None => (AUTO, &args[..]),
    };
    if !(2..=3).contains(&values.len()) { return None; }
    let mut terms = Vec::with_capacity(values.len());
    for v in values {
        let term = color_calc::parse_sum_tokens(v, channels)?;
        if !expect.accepts(&term) { return None; }
        terms.push(term.simplify());
    }
    let mut ty = terms[0].ty().or_else(|| terms[0].ty_with(Ty::LENGTH))?;
    if terms[1..].iter().any(|t| t.ty() != Some(ty)) {
        if terms.iter().all(|t| t.ty_with(Ty::LENGTH) == Some(Ty::LENGTH)) {
            ty = Ty::LENGTH;
        } else {
            return None;
        }
    }
    Some(Range { key, terms, ty })
}

impl Range<'_> {
    fn resolve(&self, r: f64, relative: bool) -> Option<Calc> {
        let mut args = [0.0; 3];
        for (t, dest) in self.terms.iter().zip(&mut args) {
            if t.ty()? != self.ty { return None; }
            *dest = t.eval(&|_| None, &|v, u| relative.then(|| crate::values::calc_relative_px(v, u)).flatten())?;
        }
        let step = (self.terms.len() == 3).then_some(args[2]);
        let mut n = color_calc::draw(r, args[0], args[1], step);
        // A continuous range is half-open. Avoid rounding its last sample
        // to the upper bound when a dimension is narrowed to the token type.
        if self.ty != Ty::NUMBER && !step.is_some_and(|s| s > 0.0) && n.is_finite()
            && args[0] < args[1] && (n as f32) as f64 >= args[1]
        {
            n = f64::from((n as f32).next_down()).max(args[0]);
        }
        Some(match self.ty {
            Ty::NUMBER => Calc::Num(n),
            Ty::PERCENT => Calc::Pct(n),
            ty => {
                let unit = match ty {
                    Ty::LENGTH => "px",
                    Ty::ANGLE => "deg",
                    Ty::TIME => "s",
                    Ty::FREQUENCY => "hz",
                    Ty::RESOLUTION => "dppx",
                    Ty::FLEX => "fr",
                    _ => return None,
                };
                Calc::Dim(n, unit.into())
            }
        })
    }

    fn specified(&self, name: &str, index: usize, args: &[Token]) -> String {
        let mut fields = Vec::new();
        match self.key {
            Key::Fixed(r) => {
                if !self.terms.iter().any(Calc::has_percentage) {
                    if let Some(value) = self.resolve(r, false) { return value.to_css(); }
                }
                let formatted = if let Some([_, v]) = arguments(args).first().map(|arg| components(arg)).as_deref() {
                    color_calc::parse_tree(v).map(|c| c.simplify().to_css())
                } else { None };
                fields.push(format!("fixed {}", formatted.unwrap_or_else(|| color_calc::fmt_number(r))));
            }
            Key::Named(id, scoped, scope) => {
                let mut words = Vec::new();
                if let Some(n) = id { words.push(rabbithole_css::media::escape_ident(n)); }
                if scoped { words.push("element-scoped".to_owned()); }
                if let Some(p) = scope { words.push(rabbithole_css::media::escape_ident(&property_key(p, name, index))); }
                fields.push(words.join(" "));
            }
        }
        fields.extend(self.terms.iter().map(Calc::to_css_bare));
        format!("random({})", fields.join(", "))
    }
}

/// Validate the dimensions of each random range and simplify its cache
/// key before a shorthand splits the declaration into longhands.
pub fn specified(name: &str, tokens: &[Token]) -> Option<Vec<Token>> {
    let pending = tokens.iter().any(|t| matches!(t, Token::Function(f)
        if !f.eq_ignore_ascii_case("random") && crate::specified_math::pending_substitution(std::slice::from_ref(t))));
    if pending || name.starts_with("--") { return Some(tokens.to_vec()); }
    let mut out = Vec::with_capacity(tokens.len());
    let mut i = 0;
    let mut index = 0;
    let mut nesting = 0usize;
    let channels = color_channels(tokens);
    while i < tokens.len() {
        match &tokens[i] {
            Token::Function(f) if f.eq_ignore_ascii_case("random") => {
                let (args, rest) = function_contents(&tokens[i + 1..])?;
                // An inner random() is simplified during substitution.
                if args.iter().any(|t| matches!(t, Token::Function(g) if g.eq_ignore_ascii_case("random"))) {
                    return Some(tokens.to_vec());
                }
                let expect = if nesting == 0 { property_expect(name, 1) } else { Expect::Any };
                let parsed = range(args, expect, channels)?;
                out.extend(rabbithole_css::Tokenizer::tokenize(&parsed.specified(name, index, args)));
                index += 1;
                i = tokens.len() - rest.len();
                continue;
            }
            Token::Function(_) | Token::OpenParen => nesting += 1,
            Token::CloseParen => nesting = nesting.saturating_sub(1),
            _ => {}
        }
        out.push(tokens[i].clone());
        i += 1;
    }
    Some(out)
}

impl<'a> FunctionEvaluation<'a> {
    fn sample(self, key: Key, index: usize) -> f64 {
        match key {
            Key::Fixed(value) => value,
            Key::Named(name, scoped, scope) => {
                let element = scoped.then_some((self.site.node, self.pseudo, self.path));
                let property = scope.map(|p| property_key(p, self.property, index));
                self.site.doc.style_sample((name, element, property))
            }
        }
    }

    /// random() is math, not a substitution function. Resolve it only
    /// after var() and untyped functions have supplied their tokens, in
    /// source order, using the grammar of the actual consuming property.
    pub(in crate::cascade) fn numbers(self, tokens: Vec<Token>) -> Option<Vec<Token>> {
        self.numbers_from(tokens, &mut 0, 0)
    }

    pub(super) fn numbers_from(self, tokens: Vec<Token>, index: &mut usize, depth: u32) -> Option<Vec<Token>> {
        if !has_numeric(&tokens) { return Some(tokens); }
        if depth > 32 { return None; }
        self.charge(tokens.len())?;
        let mut out = Vec::with_capacity(tokens.len());
        let mut i = 0;
        let channels = color_channels(&tokens);
        while i < tokens.len() {
            if matches!(&tokens[i], Token::Function(f) if f.eq_ignore_ascii_case("random")) {
                let (args, rest) = function_contents(&tokens[i + 1..])?;
                let ordinal = *index;
                *index += 1;
                let inputs = self.numbers_from(args.to_vec(), index, depth + 1)?;
                let expr = range(trim(&inputs), Expect::Any, channels)?;
                let sample = self.sample(expr.key, ordinal);
                // Fix the sample now. Keep the range as math if the receiving
                // property's percentage base, font or colour is needed.
                let depends = expr.terms.iter().any(|c| c.has_keywords() || c.has_relative_units())
                    || (expr.terms.iter().any(Calc::has_percentage)
                        && (expr.ty == Ty::LENGTH || matches!(property_expect(self.property, 1), Expect::LengthPercentage)
                            || matches!(self.property, "transform" | "stroke-width" | "stroke-dasharray" | "stroke-dashoffset")
                            || (self.property.starts_with("--") && crate::registered::lookup(self.property).is_some_and(|reg| {
                                reg.syntax.components().any(|(ty, typed, _)| typed && matches!(ty, "transform-function" | "transform-list" | "length-percentage"))
                            }))));
                if depends {
                    out.push(Token::Function("random".into()));
                    out.push(Token::Ident("fixed".into()));
                    out.push(Token::Whitespace);
                    out.push(Token::computed_number(sample));
                    for term in &expr.terms {
                        out.push(Token::Comma);
                        out.push(Token::Whitespace);
                        out.extend(rabbithole_css::Tokenizer::tokenize(&term.to_css_bare()));
                    }
                    out.push(Token::CloseParen);
                    i = tokens.len() - rest.len();
                    continue;
                }
                let value = expr.resolve(sample, true)?;
                match value {
                    Calc::Num(n) if !n.is_finite() || depth > 0 => {
                        // Preserve non-finite intermediate results and the
                        // distinction between a calculated and literal key.
                        out.extend(rabbithole_css::Tokenizer::tokenize(&format!("calc({})", value.to_css_bare())));
                    }
                    Calc::Num(n) => out.push(Token::computed_number(n)),
                    Calc::Pct(n) => out.push(Token::Percentage(n as f32)),
                    Calc::Dim(n, unit) => out.push(Token::Dimension(n as f32, unit)),
                    _ => return None,
                }
                i = tokens.len() - rest.len();
            } else {
                out.push(tokens[i].clone());
                i += 1;
            }
        }
        Some(out)
    }

    pub(super) fn typed(self, function: &str, name: &str, syntax: &rabbithole_css::function::Syntax, tokens: Vec<Token>) -> Option<Vec<Token>> {
        let value = if syntax.is_universal() || !has_numeric(&tokens) {
            tokens
        } else {
            let property = format!("{function}-{name}");
            FunctionEvaluation { property: &property, ..self }.numbers(tokens)?
        };
        super::compute_value(syntax, value)
    }

    /// The unchosen items are never substituted. In particular a missing
    /// variable there cannot invalidate the selected item.
    pub(in crate::cascade) fn random_item(self, args: &[Token], vars: &'a Vars, depth: u32, index: usize) -> Option<Vec<Token>> {
        let options = arguments(args);
        let [sharing, choices @ ..] = options.as_slice() else { return None };
        if choices.is_empty() { return None; }
        let sharing = substitute_value(unbrace(sharing), vars, depth + 1, Some(self.child(index)))?;
        let sharing = self.numbers(sharing)?;
        let r = self.sample(key(&sharing)?, index);
        let i = (r * choices.len() as f64) as usize;
        let option = *choices.get(i.min(choices.len() - 1))?;
        substitute_value(unbrace(option), vars, depth + 1, Some(self.child(index).child(i + 1)))
    }
}
