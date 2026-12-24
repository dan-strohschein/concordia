//! `#[derive(Reflect)]` for Concordia: generates a `TypeInfo` from a type's shape and doc comments.
//!
//! Use it through `concordia_reflect::Reflect`, not this crate directly.

mod attrs;
mod expand_enum;
mod expand_struct;
mod fields;
mod graph_node;
mod net_attrs;

use proc_macro::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, parse_macro_input};

/// Describes a free function for the graph node library (M4 4.9):
/// `#[graph_node(category = "Vector", pure)]` keeps the function and adds
/// `<fn>_graph_node() -> concordia_reflect::GraphFnInfo`. Use it through `concordia_reflect`.
#[proc_macro_attribute]
pub fn graph_node(args: TokenStream, item: TokenStream) -> TokenStream {
    graph_node::expand(args.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Derives `concordia_reflect::Reflect`. See the `concordia-reflect` crate docs.
#[proc_macro_derive(Reflect, attributes(reflect))]
pub fn derive_reflect(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Builder calls for the optional type-level `category`, `default`, `presentation` and `signal`.
fn extras(container: &attrs::ContainerAttrs) -> proc_macro2::TokenStream {
    let category = container
        .category
        .as_ref()
        .map(|c| quote! { .with_category(#c) });
    // Without `#[reflect(default)]`, serde's container default is the type's default too, so
    // fields left out of JSON get what serde gives them (M21 21.46).
    let serde_whole = container.serde_whole.as_ref().map(|d| match d {
        attrs::SerdeDefault::Trait => quote! { <Self as ::std::default::Default>::default() },
        attrs::SerdeDefault::Path(path) => quote! { #path() },
    });
    let reflect_whole = container.default.as_ref().map(|d| match d {
        attrs::ContainerDefault::Trait => {
            quote! { <Self as ::std::default::Default>::default() }
        }
        attrs::ContainerDefault::Expr(expr) => quote! { #expr },
    });
    let default = reflect_whole.or(serde_whole).map(|value| {
        quote! {
            .with_default(|| {
                let value: Self = #value;
                ::concordia_reflect::__private::default_json(value)
            })
        }
    });
    let presentation = container
        .presentation
        .then(|| quote! { .with_presentation() });
    let signal = container.signal.then(|| quote! { .with_signal() });
    let rpc = net_attrs::rpc_tokens(container.rpc.as_ref());
    quote! { #category #default #presentation #signal #rpc }
}

fn expand(input: &DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "Reflect does not support generic types in M0",
        ));
    }
    let container = attrs::container(&input.attrs)?;
    check_net_marks(input, &container)?;
    let shape = match &input.data {
        Data::Struct(data) => expand_struct::shape(data, &container)?,
        Data::Enum(data) => expand_enum::shape(data)?,
        Data::Union(_) => {
            return Err(syn::Error::new_spanned(
                &input.ident,
                "Reflect does not support unions; use a struct or an enum",
            ));
        }
    };
    let ident = &input.ident;
    let name = container
        .name
        .as_ref()
        .map_or_else(|| ident.to_string(), syn::LitStr::value);
    let docs = attrs::docs(&input.attrs);
    let extras = extras(&container);
    let check = container.validate.as_ref().map(|path| {
        quote! {
            fn check_valid(&self) -> ::std::result::Result<(), ::std::string::String> {
                #path(self).map_err(|e| e.to_string())
            }
        }
    });
    Ok(quote! {
        impl ::concordia_reflect::Reflect for #ident {
            fn type_info() -> &'static ::concordia_reflect::TypeInfo {
                static INFO: ::std::sync::OnceLock<::concordia_reflect::TypeInfo> =
                    ::std::sync::OnceLock::new();
                INFO.get_or_init(|| {
                    ::concordia_reflect::TypeInfo::named(
                        #name,
                        ::std::any::type_name::<Self>(),
                        #docs,
                        #shape,
                    )
                    #extras
                })
            }
            #check
        }
    })
}

/// A presentation-only type can't replicate fields or be an RPC (ADR-0063, ADR-0461).
fn check_net_marks(input: &DeriveInput, container: &attrs::ContainerAttrs) -> syn::Result<()> {
    if !container.presentation {
        return Ok(());
    }
    if container.rpc.is_some() {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "a presentation-only type can't be an rpc",
        ));
    }
    if let Data::Struct(data) = &input.data {
        for field in &data.fields {
            if attrs::field(&field.attrs)?.replicated.is_some() {
                return Err(syn::Error::new_spanned(
                    field,
                    "a presentation-only component can't have replicated fields",
                ));
            }
        }
    }
    Ok(())
}
