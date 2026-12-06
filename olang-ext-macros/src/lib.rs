//! `#[olang_ext::module]` and `#[olang_ext::object]`: an extension written
//! as plain typed Rust functions. Use them through `olang_ext`, which
//! re-exports both.

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::{format_ident, quote};
use syn::{
    Attribute, Expr, ExprArray, FnArg, GenericArgument, Ident, Item, ItemFn, ItemMod, ItemStruct,
    Lit, LitStr, Pat, PathArguments, ReturnType, Type, parse_macro_input, spanned::Spanned,
};

/// Turn a module of Rust functions into an olang module.
///
/// ```ignore
/// #[olang_ext::module(name = "image", caps = ["fs.read"], types = [Image])]
/// mod image {
///     use super::*;
///
///     /// Open a PNG or JPEG file.
///     pub fn open(path: String) -> Result<Image, String> { ... }
///
///     /// The image scaled to `w` by `h` pixels.
///     pub fn resize(cx: &Ctx, img: &Image, w: i64, h: i64) -> Result<Image, Raise> { ... }
///
///     #[func(caps = ["net"])]
///     pub fn fetch(url: String) -> Result<Image, String> { ... }
/// }
/// ```
///
/// Every `pub fn` is a function of the module; other items are left as
/// they are. A parameter `&Ctx` is the call's context (not an olang
/// argument); `&T` of an extension type borrows the value; `&str` and
/// `&[T]` borrow a converted argument; any other type converts with
/// `FromExt`. The return converts with `IntoExt`, so a Rust `Result` is
/// olang's `Ok`/`Err`; `Result<T, Raise>` raises on `Err` instead.
///
/// The attribute adds `pub fn module() -> olang_ext::Module` to the
/// module: what a project's olang installs.
#[proc_macro_attribute]
pub fn module(attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut args = ModuleArgs::default();
    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("name") {
            args.name = Some(meta.value()?.parse::<LitStr>()?);
        } else if meta.path.is_ident("doc") {
            args.doc = Some(meta.value()?.parse::<LitStr>()?);
        } else if meta.path.is_ident("caps") {
            args.caps = strings(meta.value()?.parse::<ExprArray>()?)?;
        } else if meta.path.is_ident("types") {
            let arr: ExprArray = meta.value()?.parse()?;
            for e in arr.elems {
                match e {
                    Expr::Path(p) => args.types.push(p.path),
                    other => return Err(syn::Error::new(other.span(), "a type name")),
                }
            }
        } else {
            return Err(meta.error("expected name, doc, caps or types"));
        }
        Ok(())
    });
    parse_macro_input!(attr with parser);
    let item = parse_macro_input!(item as ItemMod);
    match expand_module(args, item) {
        Ok(ts) => ts.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

/// Make a struct a value olang can hold: its `typeof` name, and returning
/// it from a function. The struct still implements `ExtObject` itself
/// (its `type_name` returns `Self::NAME`).
///
/// ```ignore
/// #[olang_ext::object(name = "Image")]
/// pub struct Image { ... }
/// ```
#[proc_macro_attribute]
pub fn object(attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut name: Option<LitStr> = None;
    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("name") {
            name = Some(meta.value()?.parse()?);
            Ok(())
        } else {
            Err(meta.error("expected name"))
        }
    });
    parse_macro_input!(attr with parser);
    let item = parse_macro_input!(item as ItemStruct);
    let ident = &item.ident;
    let name = name.unwrap_or_else(|| LitStr::new(&ident.to_string(), ident.span()));
    let (ig, tg, wc) = item.generics.split_for_impl();
    quote! {
        #item
        impl #ig ::olang_ext::Named for #ident #tg #wc {
            const NAME: &'static str = #name;
        }
        impl #ig ::olang_ext::IntoExt for #ident #tg #wc {
            fn into_ext(self) -> ::olang_ext::ExtValue {
                ::olang_ext::obj(self)
            }
        }
    }
    .into()
}

#[derive(Default)]
struct ModuleArgs {
    name: Option<LitStr>,
    doc: Option<LitStr>,
    caps: Vec<LitStr>,
    types: Vec<syn::Path>,
}

fn strings(arr: ExprArray) -> syn::Result<Vec<LitStr>> {
    arr.elems
        .into_iter()
        .map(|e| match e {
            Expr::Lit(l) => match l.lit {
                Lit::Str(s) => Ok(s),
                other => Err(syn::Error::new(other.span(), "a string")),
            },
            other => Err(syn::Error::new(other.span(), "a string")),
        })
        .collect()
}

const CAPS: &[(&str, &str)] = &[
    ("fs.read", "FsRead"),
    ("fs", "FsWrite"),
    ("fs.write", "FsWrite"),
    ("net", "Net"),
    ("db", "Db"),
    ("proc", "Proc"),
    ("env", "Env"),
];

fn cap_tokens(caps: &[LitStr]) -> syn::Result<Vec<TokenStream2>> {
    caps.iter()
        .map(|c| {
            let v = c.value();
            match CAPS.iter().find(|(n, _)| *n == v) {
                Some((_, variant)) => {
                    let id = Ident::new(variant, c.span());
                    Ok(quote!(::olang_ext::Cap::#id))
                }
                None => Err(syn::Error::new(
                    c.span(),
                    "a capability is one of \"fs.read\", \"fs\", \"net\", \"db\", \"proc\", \"env\"",
                )),
            }
        })
        .collect()
}

fn expand_module(args: ModuleArgs, mut item: ItemMod) -> syn::Result<TokenStream2> {
    let Some((brace, items)) = item.content.as_mut() else {
        return Err(syn::Error::new(
            item.span(),
            "#[olang_ext::module] needs the module's body inline: `mod name { ... }`",
        ));
    };
    let _ = brace;
    let name = args
        .name
        .unwrap_or_else(|| LitStr::new(&item.ident.to_string(), item.ident.span()));
    let doc = args
        .doc
        .unwrap_or_else(|| LitStr::new("", Span::call_site()));
    let module_caps = cap_tokens(&args.caps)?;
    let types = &args.types;

    let mut regs = Vec::new();
    let mut wrappers = Vec::new();
    for it in items.iter_mut() {
        let Item::Fn(f) = it else { continue };
        if !matches!(f.vis, syn::Visibility::Public(_)) {
            continue;
        }
        let func_caps = take_func_attr(&mut f.attrs)?;
        let (wrapper, reg) = expand_fn(f, &func_caps)?;
        wrappers.push(wrapper);
        regs.push(reg);
    }

    items.push(syn::parse_quote! {
        /// This module as olang installs it.
        pub fn module() -> ::olang_ext::Module {
            ::olang_ext::Module::new(#name)
                .doc(#doc)
                .caps(&[#(#module_caps),*])
                #(.ty(<#types as ::olang_ext::Named>::NAME))*
                #(#regs)*
        }
    });
    for w in wrappers {
        items.push(syn::parse2(w)?);
    }
    Ok(quote!(#item))
}

/// The `#[func(caps = [...])]` on a function, removed; its capabilities.
fn take_func_attr(attrs: &mut Vec<Attribute>) -> syn::Result<Vec<LitStr>> {
    let mut caps = Vec::new();
    let mut err = None;
    attrs.retain(|a| {
        if !a.path().is_ident("func") {
            return true;
        }
        if let Err(e) = a.parse_nested_meta(|meta| {
            if meta.path.is_ident("caps") {
                caps.extend(strings(meta.value()?.parse::<ExprArray>()?)?);
                Ok(())
            } else {
                Err(meta.error("expected caps"))
            }
        }) {
            err = Some(e);
        }
        false
    });
    match err {
        Some(e) => Err(e),
        None => Ok(caps),
    }
}

fn first_doc_line(attrs: &[Attribute]) -> String {
    for a in attrs {
        if a.path().is_ident("doc")
            && let syn::Meta::NameValue(nv) = &a.meta
            && let Expr::Lit(l) = &nv.value
            && let Lit::Str(s) = &l.lit
        {
            let line = s.value().trim().to_string();
            if !line.is_empty() {
                return line;
            }
        }
    }
    String::new()
}

fn last_segment(ty: &Type) -> Option<&syn::PathSegment> {
    match ty {
        Type::Path(p) => p.path.segments.last(),
        _ => None,
    }
}

fn is_named(ty: &Type, name: &str) -> bool {
    last_segment(ty).is_some_and(|s| s.ident == name)
}

/// `Result<T, Raise>`: the function raises on `Err`.
fn raises(ret: &ReturnType) -> bool {
    let ReturnType::Type(_, ty) = ret else {
        return false;
    };
    let Some(seg) = last_segment(ty) else {
        return false;
    };
    if seg.ident != "Result" {
        return false;
    }
    let PathArguments::AngleBracketed(a) = &seg.arguments else {
        return false;
    };
    matches!(a.args.iter().nth(1), Some(GenericArgument::Type(t)) if is_named(t, "Raise"))
}

fn expand_fn(f: &ItemFn, caps: &[LitStr]) -> syn::Result<(TokenStream2, TokenStream2)> {
    let fname = &f.sig.ident;
    let olang_name = LitStr::new(&fname.to_string(), fname.span());
    let wrapper = format_ident!("__olang_ext_call_{}", fname);
    let doc = LitStr::new(&first_doc_line(&f.attrs), fname.span());
    let caps = cap_tokens(caps)?;

    let mut params: Vec<LitStr> = Vec::new();
    let mut optional: Vec<bool> = Vec::new();
    let mut lets = Vec::new();
    let mut call_args = Vec::new();
    let mut index = 0usize;
    for (k, arg) in f.sig.inputs.iter().enumerate() {
        let FnArg::Typed(pt) = arg else {
            return Err(syn::Error::new(
                arg.span(),
                "a module function takes no self",
            ));
        };
        let var = format_ident!("__a{}", k);
        if let Type::Reference(r) = &*pt.ty
            && is_named(&r.elem, "Ctx")
        {
            call_args.push(quote!(__cx));
            continue;
        }
        let pname = match &*pt.pat {
            Pat::Ident(i) => i.ident.to_string().trim_start_matches('_').to_string(),
            _ => format!("arg{}", index + 1),
        };
        params.push(LitStr::new(&pname, pt.span()));
        optional.push(is_named(&pt.ty, "Option"));
        let i = index;
        index += 1;
        match &*pt.ty {
            Type::Reference(r) => {
                if r.mutability.is_some() {
                    return Err(syn::Error::new(
                        r.span(),
                        "olang values are immutable: take `&T`, not `&mut T`",
                    ));
                }
                match &*r.elem {
                    Type::Path(p) if p.path.is_ident("str") => {
                        lets.push(quote!(let #var: ::std::string::String = __args.get(#i)?;));
                        call_args.push(quote!(&#var));
                    }
                    Type::Slice(s) => {
                        let elem = &s.elem;
                        lets.push(quote!(let #var: ::std::vec::Vec<#elem> = __args.get(#i)?;));
                        call_args.push(quote!(&#var));
                    }
                    elem => {
                        lets.push(quote!(let #var: &#elem = __args.obj::<#elem>(#i)?;));
                        call_args.push(quote!(#var));
                    }
                }
            }
            ty => {
                lets.push(quote!(let #var: #ty = __args.get(#i)?;));
                call_args.push(quote!(#var));
            }
        }
    }

    // trailing `Option` parameters may be left out of a call (`name?`)
    let mut trailing = true;
    for k in (0..params.len()).rev() {
        trailing &= optional[k];
        if trailing {
            params[k] = LitStr::new(&format!("{}?", params[k].value()), params[k].span());
        }
    }

    let body = if raises(&f.sig.output) {
        quote! {
            match #fname(#(#call_args),*) {
                ::core::result::Result::Ok(v) => ::core::result::Result::Ok(::olang_ext::IntoExt::into_ext(v)),
                ::core::result::Result::Err(e) => ::core::result::Result::Err(e),
            }
        }
    } else {
        quote! {
            ::core::result::Result::Ok(::olang_ext::IntoExt::into_ext(#fname(#(#call_args),*)))
        }
    };
    let wrapper_fn = quote! {
        #[doc(hidden)]
        #[allow(unused_variables, non_snake_case)]
        fn #wrapper(
            __cx: &::olang_ext::Ctx,
            __args: &::olang_ext::Args,
        ) -> ::core::result::Result<::olang_ext::ExtValue, ::olang_ext::Raise> {
            #(#lets)*
            #body
        }
    };
    let reg = quote! {
        .func_with(#olang_name, &[#(#params),*], &[#(#caps),*], #doc, #wrapper)
    };
    Ok((wrapper_fn, reg))
}
