//! Parsing of the networking marks: field `replicated(..)` and container `rpc(..)` (M22).

use proc_macro2::TokenStream;
use quote::quote;
use syn::meta::ParseNestedMeta;

/// A parsed `#[reflect(replicated(..))]`.
pub struct ReplicatedAttr {
    condition: TokenStream,
    quantize: TokenStream,
    tolerance: f32,
}

/// A parsed `#[reflect(rpc(..))]`.
pub struct RpcAttr {
    kind: TokenStream,
    reliable: bool,
    predicted: bool,
}

/// Parses `replicated` or `replicated(<condition>?, <quantize>?, tolerance = <number>?)`.
pub fn replicated(meta: &ParseNestedMeta) -> syn::Result<ReplicatedAttr> {
    let mut out = ReplicatedAttr {
        condition: quote! { ::concordia_reflect::NetCondition::All },
        quantize: quote! { ::concordia_reflect::NetQuantize::Exact },
        tolerance: 0.0,
    };
    if meta.input.is_empty() || meta.input.peek(syn::Token![,]) {
        return Ok(out);
    }
    meta.parse_nested_meta(|inner| {
        let ident = inner.path.get_ident().map(ToString::to_string);
        match ident.as_deref() {
            Some("all") => out.condition = quote! { ::concordia_reflect::NetCondition::All },
            Some("owner_only") => {
                out.condition = quote! { ::concordia_reflect::NetCondition::OwnerOnly }
            }
            Some("skip_owner") => {
                out.condition = quote! { ::concordia_reflect::NetCondition::SkipOwner }
            }
            Some("initial_only") => {
                out.condition = quote! { ::concordia_reflect::NetCondition::InitialOnly }
            }
            Some("range") => out.quantize = range(&inner)?,
            Some("unit") => {
                let bits = bits_only(&inner, 1)?;
                out.quantize = quote! { ::concordia_reflect::NetQuantize::Unit { bits: #bits } };
            }
            Some("rotation") => {
                let bits = bits_only(&inner, 2)?;
                out.quantize =
                    quote! { ::concordia_reflect::NetQuantize::Rotation { bits: #bits } };
            }
            Some("tolerance") => {
                out.tolerance = float(&inner)?;
                if out.tolerance.is_nan() || out.tolerance < 0.0 {
                    return Err(inner.error("tolerance must be at least 0"));
                }
            }
            _ => {
                return Err(inner.error(
                    "expected a condition (`all`, `owner_only`, `skip_owner`, `initial_only`), a quantization (`range(min = .., max = .., bits = ..)`, `unit(bits = ..)`, `rotation(bits = ..)`) or `tolerance = ..`",
                ));
            }
        }
        Ok(())
    })?;
    Ok(out)
}

/// Parses `rpc(server | client | multicast, unreliable?, predicted?)`; only a server RPC predicts.
pub fn rpc(meta: &ParseNestedMeta) -> syn::Result<RpcAttr> {
    let mut kind = None;
    let mut reliable = true;
    let mut predicted = false;
    let mut server = false;
    meta.parse_nested_meta(|inner| {
        let ident = inner.path.get_ident().map(ToString::to_string);
        let parsed = match ident.as_deref() {
            Some("server") => {
                server = true;
                quote! { ::concordia_reflect::RpcKind::Server }
            }
            Some("client") => quote! { ::concordia_reflect::RpcKind::Client },
            Some("multicast") => quote! { ::concordia_reflect::RpcKind::Multicast },
            Some("unreliable") => {
                reliable = false;
                return Ok(());
            }
            Some("reliable") => return Ok(()),
            Some("predicted") => {
                predicted = true;
                return Ok(());
            }
            _ => {
                return Err(inner.error(
                    "expected `server`, `client` or `multicast`, optionally with `unreliable` or `predicted`",
                ));
            }
        };
        if kind.replace(parsed).is_some() {
            return Err(inner.error("an rpc has exactly one of `server`, `client`, `multicast`"));
        }
        Ok(())
    })?;
    let kind = kind.ok_or_else(|| meta.error("rpc needs `server`, `client` or `multicast`"))?;
    if predicted && !server {
        return Err(meta.error("only a `server` rpc can be `predicted`"));
    }
    Ok(RpcAttr {
        kind,
        reliable,
        predicted,
    })
}

/// `Option<Replicated>` as tokens.
pub fn replicated_tokens(attr: Option<&ReplicatedAttr>) -> TokenStream {
    match attr {
        Some(ReplicatedAttr {
            condition,
            quantize,
            tolerance,
        }) => quote! {
            ::std::option::Option::Some(::concordia_reflect::Replicated {
                condition: #condition,
                quantize: #quantize,
                tolerance: #tolerance,
            })
        },
        None => quote! { ::std::option::Option::None },
    }
}

/// `.with_rpc(..)` as tokens.
pub fn rpc_tokens(attr: Option<&RpcAttr>) -> Option<TokenStream> {
    attr.map(
        |RpcAttr {
             kind,
             reliable,
             predicted,
         }| {
            quote! {
                .with_rpc(::concordia_reflect::Rpc {
                    kind: #kind,
                    reliable: #reliable,
                    predicted: #predicted,
                })
            }
        },
    )
}

fn range(meta: &ParseNestedMeta) -> syn::Result<TokenStream> {
    let (mut min, mut max, mut bits) = (None, None, None);
    meta.parse_nested_meta(|inner| {
        match inner.path.get_ident().map(ToString::to_string).as_deref() {
            Some("min") => min = Some(float(&inner)?),
            Some("max") => max = Some(float(&inner)?),
            Some("bits") => bits = Some(bit_count(&inner, 1)?),
            _ => return Err(inner.error("expected `min`, `max` or `bits`")),
        }
        Ok(())
    })?;
    match (min, max, bits) {
        (Some(min), Some(max), Some(bits)) if min < max => Ok(quote! {
            ::concordia_reflect::NetQuantize::Range { min: #min, max: #max, bits: #bits }
        }),
        (Some(min), Some(max), Some(_)) => {
            Err(meta.error(format!("range min ({min}) must be below max ({max})")))
        }
        _ => Err(meta.error("range needs `min`, `max` and `bits`")),
    }
}

fn bits_only(meta: &ParseNestedMeta, least: u8) -> syn::Result<u8> {
    let mut bits = None;
    meta.parse_nested_meta(|inner| {
        if inner.path.is_ident("bits") {
            bits = Some(bit_count(&inner, least)?);
            Ok(())
        } else {
            Err(inner.error("expected `bits = ..`"))
        }
    })?;
    bits.ok_or_else(|| meta.error("needs `bits = ..`"))
}

fn bit_count(meta: &ParseNestedMeta, least: u8) -> syn::Result<u8> {
    let lit: syn::LitInt = meta.value()?.parse()?;
    let bits: u8 = lit.base10_parse()?;
    if (least..=32).contains(&bits) {
        Ok(bits)
    } else {
        Err(syn::Error::new_spanned(
            lit,
            format!("bits must be {least}–32"),
        ))
    }
}

fn float(meta: &ParseNestedMeta) -> syn::Result<f32> {
    let expr: syn::Expr = meta.value()?.parse()?;
    let (negative, lit) = match &expr {
        syn::Expr::Unary(u) if matches!(u.op, syn::UnOp::Neg(_)) => (true, &*u.expr),
        other => (false, other),
    };
    let value = match lit {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Float(f),
            ..
        }) => f.base10_parse::<f32>()?,
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Int(i),
            ..
        }) => i.base10_parse::<f32>()?,
        _ => return Err(syn::Error::new_spanned(&expr, "expected a numeric literal")),
    };
    Ok(if negative { -value } else { value })
}
