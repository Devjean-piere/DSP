use proc_macro::TokenStream;
use proc_macro2::{Ident, Span};
use quote::{format_ident, quote};
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use syn::{parse_macro_input, LitStr};

#[derive(Deserialize, Clone, Debug)]
struct SliceSpec {
    #[serde(rename = "type")]
    field_type: String,
    name: String,
}

#[derive(Deserialize, Clone, Debug)]
struct OptionSpec {
    value: String,
    wire: u8,
    payload: String,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(untagged)]
enum HeaderFieldSpec {
    Options {
        #[serde(rename = "type")]
        field_type: String, // "Options"
        name: String,
        #[serde(default = "default_u8")]
        value_type: String,
        options: Vec<OptionSpec>,
    },
    Field(SliceSpec),
}

fn default_u8() -> String {
    "u8".to_string()
}

#[derive(Deserialize, Debug)]
struct ProtocolSchema {
    #[serde(alias = "headder")]
    header: Vec<HeaderFieldSpec>,
    payloads: HashMap<String, Vec<SliceSpec>>,
}

struct MacroInput {
    enum_name: Ident,
    schema_path: String,
}

impl syn::parse::Parse for MacroInput {
    fn parse(input: syn::parse::ParseStream) -> syn::Result<Self> {
        let enum_name: Ident = input.parse()?;
        input.parse::<syn::Token![,]>()?;
        let path_lit: LitStr = input.parse()?;
        Ok(Self {
            enum_name,
            schema_path: path_lit.value(),
        })
    }
}

fn map_type(ty: &str) -> Result<proc_macro2::TokenStream, String> {
    match ty {
        "MagicByte" | "u8" => Ok(quote!(u8)),
        "i16" => Ok(quote!(i16)),
        "u16" => Ok(quote!(u16)),
        "i32" => Ok(quote!(i32)),
        "u32" => Ok(quote!(u32)),
        "f32" => Ok(quote!(f32)),
        "f64" => Ok(quote!(f64)),
        other => Err(format!("Unbekannter Feldtyp im Schema: {other}")),
    }
}

fn to_pascal_case(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                None => String::new(),
                Some(first) => {
                    let mut out = first.to_uppercase().collect::<String>();
                    out.push_str(&chars.as_str().to_lowercase());
                    out
                }
            }
        })
        .collect()
}

fn gen_pack_slice(spec: &SliceSpec, var_ident: &Ident) -> Result<proc_macro2::TokenStream, String> {
    let _ = map_type(&spec.field_type)?;
    if spec.field_type == "MagicByte" || spec.field_type == "u8" {
        Ok(quote! {
            out.push(*#var_ident);
        })
    } else {
        Ok(quote! {
            out.extend_from_slice(&#var_ident.to_le_bytes());
        })
    }
}

fn gen_unpack_slice(spec: &SliceSpec) -> Result<proc_macro2::TokenStream, String> {
    let ident = Ident::new(&spec.name, Span::call_site());
    let ty = map_type(&spec.field_type)?;

    if spec.field_type == "MagicByte" || spec.field_type == "u8" {
        Ok(quote! {
            let #ident: #ty = *buf.get(offset)?;
            offset += 1;
        })
    } else {
        Ok(quote! {
            let #ident: #ty = {
                const LEN: usize = ::core::mem::size_of::<#ty>();
                let bytes: [u8; LEN] = buf.get(offset..offset + LEN)?.try_into().ok()?;
                offset += LEN;
                <#ty>::from_le_bytes(bytes)
            };
        })
    }
}

#[proc_macro]
pub fn define_protocol(input: TokenStream) -> TokenStream {
    let MacroInput {
        enum_name,
        schema_path
    } = parse_macro_input!(input as MacroInput);

    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".into());
    let full_path = PathBuf::from(manifest_dir).join(&schema_path);

    let raw_json = fs::read_to_string(&full_path)
        .unwrap_or_else(|e| panic!("Konnte Schema '{}' nicht lesen: {e}", full_path.display()));

    let canonical_path = full_path.canonicalize().unwrap_or(full_path);
    let include_path_str = canonical_path.to_string_lossy().into_owned();

    let schema: ProtocolSchema = serde_json::from_str(&raw_json)
        .unwrap_or_else(|e| panic!("Ungültiges Schema-JSON in '{}': {e}", include_path_str));

    eprintln!("[define_protocol] Schema geladen: {}", include_path_str);
    eprintln!("[define_protocol] Payloads: {:?}", schema.payloads);

    let mut pre_header_slices: Vec<SliceSpec> = Vec::new();
    let mut options_spec: Option<(String, String, Vec<OptionSpec>)> = None;

    for item in &schema.header {
        match item {
            HeaderFieldSpec::Field(s) => {
                if options_spec.is_none() {
                    pre_header_slices.push(s.clone());
                } else {
                    panic!("Felder nach 'Options' im Header werden aktuell nicht unterstützt");
                }
            }
            HeaderFieldSpec::Options {
                field_type,
                name,
                value_type,
                options,
            } => {
                if field_type != "Options" {
                    panic!("Unerwarteter Header-Eintrag mit type='{field_type}'");
                }
                if options_spec.is_some() {
                    panic!("Pro Header ist aktuell genau ein 'Options'-Feld erlaubt");
                }
                options_spec = Some((name.clone(), value_type.clone(), options.clone()));
            }
        }
    }

    let (opt_name, opt_val_type, options) = options_spec
        .unwrap_or_else(|| panic!("Im 'header' fehlt ein Eintrag mit \"type\": \"Options\""));
    let opt_wire_ty = map_type(&opt_val_type)
        .unwrap_or_else(|msg| panic!("{msg} (Options '{}')", opt_name));
    let _ = Ident::new(&opt_name, Span::call_site());

    let mut variants = Vec::new();
    let mut pack_arms = Vec::new();
    let mut unpack_option_arms = Vec::new();

    for pre in &pre_header_slices {
        let _ = map_type(&pre.field_type)
            .unwrap_or_else(|msg| panic!("{msg} (Header-Feld '{}')", pre.name));
    }

    for opt in &options {
        let payload_slices = schema.payloads.get(&opt.payload).unwrap_or_else(|| {
            panic!(
                "Payload '{}' für Option '{}' ist unter 'payloads' nicht definiert",
                opt.payload, opt.value
            )
        });

        let variant_ident = format_ident!("{}", to_pascal_case(&opt.value));
        let wire_val = opt.wire;

        let mut variant_fields = Vec::new();
        let mut pattern_bindings = Vec::new();
        let mut pack_body = Vec::new();
        let mut unpack_payload_stmts = Vec::new();
        let mut construct_fields = Vec::new();

        for pre in &pre_header_slices {
            let ident = Ident::new(&pre.name, Span::call_site());
            let ty = map_type(&pre.field_type).unwrap();
            variant_fields.push(quote! { #ident: #ty });
            pattern_bindings.push(quote! { #ident });
            construct_fields.push(quote! { #ident });
            pack_body.push(gen_pack_slice(pre, &ident).unwrap());
        }

        if opt_val_type == "u8" {
            pack_body.push(quote! {
                out.push(#wire_val);
            });
        } else {
            pack_body.push(quote! {
                let wire_typed: #opt_wire_ty = #wire_val as #opt_wire_ty;
                out.extend_from_slice(&wire_typed.to_le_bytes());
            });
        }

        for p_slice in payload_slices {
            let ident = Ident::new(&p_slice.name, Span::call_site());
            let ty = map_type(&p_slice.field_type)
                .unwrap_or_else(|msg| panic!("{msg} (Payload-Feld '{}')", p_slice.name));
            variant_fields.push(quote! { #ident: #ty });
            pattern_bindings.push(quote! { #ident });
            construct_fields.push(quote! { #ident });
            pack_body.push(gen_pack_slice(p_slice, &ident).unwrap());
            unpack_payload_stmts.push(gen_unpack_slice(p_slice).unwrap());
        }

        variants.push(quote! {
            #variant_ident {
                #(#variant_fields,)*
            }
        });

        pack_arms.push(quote! {
            Self::#variant_ident { #(#pattern_bindings,)* } => {
                #(#pack_body)*
            }
        });

        unpack_option_arms.push(quote! {
            #wire_val => {
                #(#unpack_payload_stmts)*
                ::core::option::Option::Some(Self::#variant_ident {
                    #(#construct_fields,)*
                })
            }
        });
    }

    let unpack_pre_stmts: Vec<_> = pre_header_slices
        .iter()
        .map(|s| gen_unpack_slice(s).unwrap())
        .collect();

    let read_opt_stmt = if opt_val_type == "u8" {
        quote! {
            let opt_code: #opt_wire_ty = *buf.get(offset)?;
            offset += 1;
        }
    } else {
        quote! {
            let opt_code: #opt_wire_ty = {
                const LEN: usize = ::core::mem::size_of::<#opt_wire_ty>();
                let bytes: [u8; LEN] = buf.get(offset..offset + LEN)?.try_into().ok()?;
                offset += LEN;
                <#opt_wire_ty>::from_le_bytes(bytes)
            };
        }
    };

    let expanded = quote! {
        const _: &[u8] = include_bytes!(#include_path_str);

        #[derive(Debug, Clone, Copy, PartialEq)]
        pub enum #enum_name {
            #(#variants,)*
        }

        impl #enum_name {
            pub fn pack(&self) -> ::std::vec::Vec<u8> {
                let mut out = ::std::vec::Vec::new();
                match self {
                    #(#pack_arms)*
                }
                out
            }

            pub fn unpack(buf: &[u8]) -> ::core::option::Option<Self> {
                let mut offset: usize = 0;
                #(#unpack_pre_stmts)*
                #read_opt_stmt
                match opt_code {
                    #(#unpack_option_arms)*
                    _ => ::core::option::Option::None,
                }
            }
        }
    };

    expanded.into()
}