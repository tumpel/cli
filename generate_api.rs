use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::Path;
use std::process::Command;

use proc_macro2::TokenStream;
use progenitor_impl::{GenerationSettings, Generator, TypeImpl};
use quote::quote;
use schemars::schema::{InstanceType, SchemaObject};

use crate::{OPENAPI_SHA256, PROTOCOL_VERSION};

pub fn generate_api(out_dir: &Path) -> Result<(), String> {
    let text = released_openapi(out_dir)?;
    let spec: openapiv3::OpenAPI = serde_json::from_str(&text)
        .map_err(|e| format!("the openapi.json of tumpel/protocol v{PROTOCOL_VERSION} is not OpenAPI 3.0: {e}"))?;
    let document: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| format!("the openapi.json of tumpel/protocol v{PROTOCOL_VERSION} is not JSON: {e}"))?;
    write(&out_dir.join("api.rs"), &generated(&spec)?)?;
    write(&out_dir.join("TenantConfig.json"), &tenant_config_schema(&document)?)
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("writing {}: {e}", path.display()))
}

fn run(command: &mut Command, what: &str) -> Result<Vec<u8>, String> {
    let output = command
        .output()
        .map_err(|e| format!("{what} did not start: {e}; install it and build again"))?;
    if !output.status.success() {
        return Err(format!(
            "{what} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(output.stdout)
}

fn released_openapi(out_dir: &Path) -> Result<String, String> {
    let url = format!(
        "https://github.com/tumpel/protocol/releases/download/v{PROTOCOL_VERSION}/tumpel-openapi-{PROTOCOL_VERSION}.tgz"
    );
    let archive = run(
        Command::new("curl").args(["--fail", "--silent", "--show-error", "--location", &url]),
        &format!("downloading {url} with curl"),
    )?;
    let digest: String = ring::digest::digest(&ring::digest::SHA256, &archive)
        .as_ref()
        .iter()
        .fold(String::with_capacity(64), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        });
    if digest != OPENAPI_SHA256 {
        return Err(format!(
            "{url} has sha256 {digest}, not the pinned {OPENAPI_SHA256}; pin the digest the release lists"
        ));
    }
    let path = out_dir.join(format!("tumpel-openapi-{PROTOCOL_VERSION}.tgz"));
    std::fs::write(&path, archive).map_err(|e| format!("writing {}: {e}", path.display()))?;
    let text = run(
        Command::new("tar").arg("-xzOf").arg(&path).arg("package/openapi.json"),
        &format!("extracting package/openapi.json from {} with tar", path.display()),
    )?;
    String::from_utf8(text).map_err(|e| format!("the openapi.json in {url} is not UTF-8: {e}"))
}

fn tenant_config_schema(document: &serde_json::Value) -> Result<String, String> {
    let schemas = document
        .pointer("/components/schemas")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| "the released openapi.json holds no components.schemas".to_string())?;
    let prefix = "#/components/schemas/";
    let mut reached = BTreeSet::new();
    let mut pending = vec!["TenantConfig".to_string()];
    while let Some(name) = pending.pop() {
        if !reached.insert(name.clone()) {
            continue;
        }
        let schema = schemas
            .get(&name)
            .ok_or_else(|| format!("the released openapi.json references {name}, which it does not define"))?;
        let mut stack = vec![schema];
        while let Some(value) = stack.pop() {
            match value {
                serde_json::Value::Object(object) => {
                    if let Some(target) = object
                        .get("$ref")
                        .and_then(serde_json::Value::as_str)
                        .and_then(|target| target.strip_prefix(prefix))
                    {
                        pending.push(target.to_string());
                    }
                    stack.extend(object.values());
                }
                serde_json::Value::Array(items) => stack.extend(items),
                _ => {}
            }
        }
    }
    let defs: serde_json::Map<String, serde_json::Value> = reached
        .into_iter()
        .filter_map(|name| schemas.get(&name).map(|schema| (name, closed(schema.clone()))))
        .collect();
    let schema = serde_json::json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$ref": format!("{prefix}TenantConfig"),
        "$defs": defs,
    });
    serde_json::to_string(&schema)
        .map(|text| text.replace(prefix, "#/$defs/"))
        .map_err(|e| format!("serializing the TenantConfig schema: {e}"))
}

fn closed(mut schema: serde_json::Value) -> serde_json::Value {
    if let Some(object) = schema.as_object_mut() {
        if object.contains_key("properties") && !object.contains_key("additionalProperties") {
            object.insert("additionalProperties".to_string(), serde_json::Value::Bool(false));
        }
    }
    schema
}

fn settings() -> GenerationSettings {
    let mut settings = GenerationSettings::default();
    settings.with_conversion(
        SchemaObject {
            instance_type: Some(InstanceType::String.into()),
            format: Some("date-time".to_string()),
            ..SchemaObject::default()
        },
        "::chrono::DateTime<::chrono::FixedOffset>",
        [TypeImpl::Display, TypeImpl::FromStr].into_iter(),
    );
    settings.with_derive("PartialEq");
    settings
}

fn generated(spec: &openapiv3::OpenAPI) -> Result<String, String> {
    let mut tokens = Generator::new(&settings())
        .generate_tokens(spec)
        .map_err(|e| format!("progenitor rejected the released openapi.json: {e}"))?;
    tokens.extend(enum_constants(spec)?);
    let mut file: syn::File = syn::parse2(tokens).map_err(|e| format!("progenitor emitted invalid Rust: {e}"))?;
    open_enums(&mut file)?;
    discriminate_enums(&mut file, spec)?;
    exclusive_unions(&mut file, spec)?;
    let types = types_module(&mut file)?;
    keep_empty_lists(types, "LimitsPatch", &["usage"])?;
    keep_empty_lists(types, "OwnLimits", &["usage"])?;
    keep_empty_lists(types, "TenantLimits", &["signals"])?;
    string_newtypes(types)?;
    unrecognised_predicates(types);
    Ok(prettyplease::unparse(&file))
}

type NamedValues = (Vec<String>, Vec<i64>);

fn screaming(name: &str) -> String {
    let mut screamed = String::new();
    for (index, letter) in name.chars().enumerate() {
        if index > 0 && letter.is_ascii_uppercase() {
            screamed.push('_');
        }
        screamed.push(letter.to_ascii_uppercase());
    }
    screamed
}

fn bound_values(name: &str, schema: &openapiv3::Schema) -> Result<Option<NamedValues>, String> {
    let Some(names) = schema.schema_data.extensions.get("x-bound-names") else {
        return Ok(None);
    };
    let openapiv3::SchemaKind::Type(openapiv3::Type::Integer(integer)) = &schema.schema_kind else {
        return Err(format!("{name} carries x-bound-names but is no integer"));
    };
    let names: Vec<String> = serde_json::from_value(names.clone())
        .map_err(|e| format!("{name} x-bound-names is not a list of names: {e}"))?;
    let (Some(minimum), Some(maximum)) = (integer.minimum, integer.maximum) else {
        return Err(format!("{name} carries x-bound-names without both bounds"));
    };
    Ok(Some((names, vec![minimum, maximum])))
}

fn named_values(name: &str, schema: &openapiv3::Schema) -> Result<Option<NamedValues>, String> {
    let Some(names) = schema.schema_data.extensions.get("x-enum-varnames") else {
        return bound_values(name, schema);
    };
    let openapiv3::SchemaKind::Type(openapiv3::Type::Integer(integer)) = &schema.schema_kind else {
        return Err(format!("{name} carries x-enum-varnames but is no integer enum"));
    };
    let names: Vec<String> = serde_json::from_value(names.clone())
        .map_err(|e| format!("{name} x-enum-varnames is not a list of names: {e}"))?;
    let values: Vec<i64> = integer
        .enumeration
        .iter()
        .copied()
        .collect::<Option<_>>()
        .ok_or_else(|| format!("{name} lists a null enum value"))?;
    Ok(Some((names, values)))
}

fn enum_constants(spec: &openapiv3::OpenAPI) -> Result<TokenStream, String> {
    let mut tokens = TokenStream::new();
    let Some(components) = &spec.components else {
        return Ok(tokens);
    };
    for (name, schema) in &components.schemas {
        let openapiv3::ReferenceOr::Item(schema) = schema else {
            continue;
        };
        let Some((names, values)) = named_values(name, schema)? else {
            continue;
        };
        if names.len() != values.len() {
            return Err(format!(
                "{name} names {} of its {} enum values",
                names.len(),
                values.len()
            ));
        }
        let width = if values.iter().all(|value| u16::try_from(*value).is_ok()) {
            quote!(u16)
        } else {
            quote!(i64)
        };
        let type_name = quote::format_ident!("{}", rust_name(name));
        let constants = names.iter().zip(&values).map(|(member, value)| {
            let constant = quote::format_ident!("{}", screaming(member));
            let literal = proc_macro2::Literal::i64_unsuffixed(*value);
            quote! { pub const #constant: #width = #literal; }
        });
        tokens.extend(quote! { impl types::#type_name { #(#constants)* } });
    }
    Ok(tokens)
}

fn rust_name(name: &str) -> String {
    name.replace(|letter: char| !letter.is_ascii_alphanumeric(), "")
}

fn implements(implemented: &syn::ItemImpl, type_name: &str, trait_name: &str) -> bool {
    let self_named = matches!(&*implemented.self_ty, syn::Type::Path(path) if path.path.is_ident(type_name));
    let trait_named = implemented
        .trait_
        .as_ref()
        .and_then(|(path, _)| path.segments.last())
        .is_some_and(|segment| segment.ident == trait_name);
    self_named && trait_named
}

fn without_derive(attribute: &mut syn::Attribute, name: &str) -> Result<(), String> {
    if !attribute.path().is_ident("derive") {
        return Ok(());
    }
    let derived = attribute
        .parse_args_with(syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated)
        .map_err(|e| format!("progenitor emitted a derive list syn cannot read: {e}"))?;
    let kept = derived
        .into_iter()
        .filter(|path| path.segments.last().is_none_or(|segment| segment.ident != name));
    *attribute = syn::parse_quote!(#[derive(#(#kept),*)]);
    Ok(())
}

fn display_unrecognised(implemented: &mut syn::ItemImpl) -> bool {
    let Some(syn::ImplItem::Fn(fmt)) = implemented.items.first_mut() else {
        return false;
    };
    let Some(syn::Stmt::Expr(syn::Expr::Match(matched), _)) = fmt.block.stmts.last_mut() else {
        return false;
    };
    matched
        .arms
        .push(syn::parse_quote!(Self::Unrecognised(ref code) => f.write_str(code)));
    true
}

fn open_structs(types: &mut [syn::Item], names: &BTreeSet<String>) -> Result<(), String> {
    for item in types {
        let syn::Item::Struct(declared) = item else {
            continue;
        };
        if !names.contains(&declared.ident.to_string()) {
            continue;
        }
        let mut kept = Vec::with_capacity(declared.attrs.len());
        for attribute in declared.attrs.drain(..) {
            if !attribute.path().is_ident("serde") {
                kept.push(attribute);
                continue;
            }
            let options = attribute
                .parse_args_with(syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)
                .map_err(|e| format!("progenitor emitted a serde attribute syn cannot read: {e}"))?;
            let options: Vec<syn::Meta> = options
                .into_iter()
                .filter(|option| !option.path().is_ident("deny_unknown_fields"))
                .collect();
            if !options.is_empty() {
                kept.push(syn::parse_quote!(#[serde(#(#options),*)]));
            }
        }
        declared.attrs = kept;
    }
    Ok(())
}

fn keep_empty_lists(types: &mut [syn::Item], name: &str, lists: &[&str]) -> Result<(), String> {
    for item in types {
        let syn::Item::Struct(declared) = item else {
            continue;
        };
        if declared.ident != name {
            continue;
        }
        for field in &mut declared.fields {
            if !field
                .ident
                .as_ref()
                .is_some_and(|ident| lists.iter().any(|list| ident == list))
            {
                continue;
            }
            let Some(attribute) = field
                .attrs
                .iter_mut()
                .find(|attribute| attribute_names(attribute, "serde", "Vec::is_empty"))
            else {
                continue;
            };
            let mut options = attribute
                .parse_args_with(syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)
                .map_err(|e| format!("progenitor emitted a serde attribute syn cannot read: {e}"))?;
            for option in &mut options {
                if option.path().is_ident("skip_serializing_if") {
                    *option = syn::parse_quote!(skip_serializing_if = "::std::option::Option::is_none");
                }
            }
            *attribute = syn::parse_quote!(#[serde(#options)]);
            let list = &field.ty;
            field.ty = syn::parse_quote!(::std::option::Option<#list>);
        }
    }
    Ok(())
}

fn object_properties<'a>(components: &'a openapiv3::Components, name: &syn::Ident) -> Option<BTreeSet<&'a str>> {
    let schema = components.schemas.iter().find_map(|(component, schema)| {
        if name != &rust_name(component) {
            return None;
        }
        match schema {
            openapiv3::ReferenceOr::Item(schema) => Some(schema),
            openapiv3::ReferenceOr::Reference { .. } => None,
        }
    })?;
    let openapiv3::SchemaKind::Type(openapiv3::Type::Object(object)) = &schema.schema_kind else {
        return None;
    };
    Some(object.properties.keys().map(String::as_str).collect())
}

fn attribute_names(attribute: &syn::Attribute, path: &str, word: &str) -> bool {
    attribute.path().is_ident(path) && quote!(#attribute).to_string().contains(word)
}

fn exclusive_unions(file: &mut syn::File, spec: &openapiv3::OpenAPI) -> Result<(), String> {
    let Some(components) = &spec.components else {
        return Ok(());
    };
    let types = types_module(file)?;
    let mut implementations = Vec::new();
    let mut opened = BTreeSet::new();
    for item in &mut *types {
        let syn::Item::Enum(declared) = item else {
            continue;
        };
        let untagged = declared
            .attrs
            .iter()
            .any(|attribute| attribute_names(attribute, "serde", "untagged"));
        let decoded = declared
            .attrs
            .iter()
            .any(|attribute| attribute_names(attribute, "derive", "Deserialize"));
        if !untagged || !decoded {
            continue;
        }
        let members: Option<Vec<_>> = declared
            .variants
            .iter()
            .filter(|variant| variant.ident != "Unrecognised")
            .map(|variant| {
                let (member, payload, payload_name) = variant_payload(variant)?;
                Some((
                    member.clone(),
                    payload.clone(),
                    payload_name.to_string(),
                    object_properties(components, payload_name)?,
                ))
            })
            .collect();
        let Some(members) = members.filter(|members| !members.is_empty()) else {
            continue;
        };
        let name = declared.ident.clone();
        let mut declared_earlier: BTreeSet<&str> = BTreeSet::new();
        let mut attempts = Vec::new();
        for (member, payload, payload_name, properties) in &members {
            let excluded: Vec<&str> = declared_earlier.difference(properties).copied().collect();
            attempts.push(quote! {
                let excluded: &[&str] = &[#(#excluded),*];
                if !excluded.iter().any(|key| value.get(*key).is_some()) {
                    if let Ok(parsed) = ::serde_json::from_value::<#payload>(value.clone()) {
                        return Ok(Self::#member(parsed));
                    }
                }
            });
            if !excluded.is_empty() && properties.is_subset(&declared_earlier) {
                opened.insert(payload_name.clone());
            }
            declared_earlier.extend(properties.iter().copied());
        }
        for attribute in &mut declared.attrs {
            without_derive(attribute, "Deserialize")?;
        }
        implementations.push(syn::parse_quote! {
            impl<'de> ::serde::Deserialize<'de> for #name {
                fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
                where D: ::serde::Deserializer<'de> {
                    let value = <::serde_json::Value as ::serde::Deserialize>::deserialize(deserializer)?;
                    #(#attempts)*
                    Ok(Self::Unrecognised(value))
                }
            }
        });
    }
    open_structs(types, &opened)?;
    types.extend(implementations);
    Ok(())
}

fn open_enum(items: &mut [syn::Item], name: &str) -> Result<(), String> {
    let mut opened = false;
    let mut displayed = false;
    let mut union = false;
    for item in items {
        match item {
            syn::Item::Enum(declared) if declared.ident == name => {
                for attribute in &mut declared.attrs {
                    without_derive(attribute, "Copy")?;
                }
                union = declared
                    .variants
                    .iter()
                    .any(|variant| !matches!(variant.fields, syn::Fields::Unit));
                let fallback = if union {
                    syn::parse_quote!(Unrecognised(::serde_json::Value))
                } else {
                    syn::parse_quote!(
                        #[serde(untagged)]
                        Unrecognised(::std::string::String)
                    )
                };
                declared.variants.push(fallback);
                opened = true;
            }
            syn::Item::Impl(implemented) if implements(implemented, name, "Display") => {
                displayed = display_unrecognised(implemented);
            }
            _ => {}
        }
    }
    if opened && (displayed || union) {
        return Ok(());
    }
    Err(format!(
        "progenitor emitted no enum {name} with a Display match to open"
    ))
}

fn types_module(file: &mut syn::File) -> Result<&mut Vec<syn::Item>, String> {
    file.items
        .iter_mut()
        .find_map(|item| match item {
            syn::Item::Mod(module) if module.ident == "types" => module.content.as_mut().map(|(_, items)| items),
            _ => None,
        })
        .ok_or_else(|| "progenitor emitted no types module".to_string())
}

fn open_enums(file: &mut syn::File) -> Result<(), String> {
    let types = types_module(file)?;
    let names: Vec<String> = types
        .iter()
        .filter_map(|item| match item {
            syn::Item::Enum(declared) => Some(declared.ident.to_string()),
            _ => None,
        })
        .collect();
    names.iter().try_for_each(|name| open_enum(types, name))
}

fn variant_payload(variant: &syn::Variant) -> Option<(&syn::Ident, &syn::Type, &syn::Ident)> {
    let syn::Fields::Unnamed(fields) = &variant.fields else {
        return None;
    };
    let field = fields.unnamed.first()?;
    let syn::Type::Path(payload) = &field.ty else {
        return None;
    };
    Some((&variant.ident, &field.ty, &payload.path.segments.last()?.ident))
}

fn literal_property<'a>(schema: &'a openapiv3::Schema, property: &str) -> Option<&'a str> {
    let openapiv3::SchemaKind::Type(openapiv3::Type::Object(object)) = &schema.schema_kind else {
        return None;
    };
    let openapiv3::ReferenceOr::Item(kind) = object.properties.get(property)? else {
        return None;
    };
    let openapiv3::SchemaKind::Type(openapiv3::Type::String(string)) = &kind.schema_kind else {
        return None;
    };
    let [Some(value)] = string.enumeration.as_slice() else {
        return None;
    };
    Some(value)
}

type KindMapping = (String, Option<String>, syn::Ident, syn::Type);
type KindVariant = (Option<String>, syn::Ident, syn::Type);

fn inferred_kind_mapping(declared: &syn::ItemEnum, components: &openapiv3::Components) -> Option<Vec<KindMapping>> {
    let mut mappings = Vec::new();
    for variant in declared
        .variants
        .iter()
        .filter(|variant| variant.ident != "Unrecognised")
    {
        let (member, payload, payload_name) = variant_payload(variant)?;
        let schema = components.schemas.iter().find_map(|(component, schema)| {
            if payload_name != &rust_name(component) {
                return None;
            }
            match schema {
                openapiv3::ReferenceOr::Item(schema) => Some(schema),
                openapiv3::ReferenceOr::Reference { .. } => None,
            }
        })?;
        mappings.push((
            literal_property(schema, "kind")?.to_string(),
            literal_property(schema, "state").map(str::to_string),
            member.clone(),
            payload.clone(),
        ));
    }
    (!mappings.is_empty()).then_some(mappings)
}

fn decoding_arms(mappings: Vec<KindMapping>) -> Result<Vec<TokenStream>, String> {
    let mut groups: Vec<(String, Vec<KindVariant>)> = Vec::new();
    for (value, state, member, payload) in mappings {
        if let Some((_, variants)) = groups.iter_mut().find(|(known, _)| known == &value) {
            variants.push((state, member, payload));
            continue;
        }
        groups.push((value, vec![(state, member, payload)]));
    }
    groups
        .into_iter()
        .map(|(value, variants)| {
            let states = variants
                .iter()
                .map(|(state, _, _)| state.clone())
                .collect::<Option<Vec<_>>>();
            let unique_states = variants.len() > 1
                && states.as_ref().is_some_and(|states| {
                    let mut unique = BTreeSet::new();
                    states.iter().all(|state| unique.insert(state))
                });
            let body = if unique_states {
                let mut arms = Vec::new();
                for (state, member, payload) in variants {
                    let state = state.ok_or_else(|| "a literal-state group lost its state".to_string())?;
                    arms.push(quote! {
                        Some(#state) => Self::#member(
                            ::serde_json::from_value::<#payload>(value.clone())
                                .map_err(::serde::de::Error::custom)?
                        )
                    });
                }
                quote! {
                    match value.get("state").and_then(::serde_json::Value::as_str) {
                        #(#arms,)*
                        _ => Self::Unrecognised(value),
                    }
                }
            } else {
                let (last, earlier) = variants
                    .split_last()
                    .ok_or_else(|| "a discriminator group contains no variants".to_string())?;
                let (_, last_member, last_payload) = last;
                earlier.iter().rev().fold(
                    quote! {
                        Self::#last_member(
                            ::serde_json::from_value::<#last_payload>(value.clone())
                                .map_err(::serde::de::Error::custom)?
                        )
                    },
                    |fallback, (_, member, payload)| {
                        quote! {
                            match ::serde_json::from_value::<#payload>(value.clone()) {
                                Ok(parsed) => Self::#member(parsed),
                                Err(_) => #fallback,
                            }
                        }
                    },
                )
            };
            Ok(quote! { Some(#value) => { #body } })
        })
        .collect()
}

fn discriminate_enums(file: &mut syn::File, spec: &openapiv3::OpenAPI) -> Result<(), String> {
    let Some(components) = &spec.components else {
        return Ok(());
    };
    let types = types_module(file)?;
    let mut implementations = Vec::new();
    for item in &mut *types {
        let syn::Item::Enum(declared) = item else {
            continue;
        };
        let name = &declared.ident;
        let schema = components
            .schemas
            .iter()
            .find(|(component, _)| name == &rust_name(component))
            .and_then(|(_, schema)| match schema {
                openapiv3::ReferenceOr::Item(schema) => Some(schema),
                openapiv3::ReferenceOr::Reference { .. } => None,
            });
        let (tag, mappings) =
            if let Some(discriminator) = schema.and_then(|schema| schema.schema_data.discriminator.as_ref()) {
                let mut mappings = Vec::new();
                for variant in &declared.variants {
                    let Some((member, payload, payload_name)) = variant_payload(variant) else {
                        continue;
                    };
                    for (value, target) in &discriminator.mapping {
                        if target
                            .rsplit('/')
                            .next()
                            .is_none_or(|component| payload_name != &rust_name(component))
                        {
                            continue;
                        }
                        mappings.push((value.clone(), None, member.clone(), payload.clone()));
                    }
                }
                (discriminator.property_name.clone(), mappings)
            } else {
                let Some(mappings) = inferred_kind_mapping(declared, components) else {
                    continue;
                };
                ("kind".to_string(), mappings)
            };
        if mappings.is_empty() {
            return Err(format!("{name} has a discriminator but no generated variants match it"));
        }
        let arms = decoding_arms(mappings)?;
        for attribute in &mut declared.attrs {
            without_derive(attribute, "Deserialize")?;
        }
        implementations.push(syn::parse_quote! {
            impl<'de> ::serde::Deserialize<'de> for #name {
                fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
                where D: ::serde::Deserializer<'de> {
                    let value = <::serde_json::Value as ::serde::Deserialize>::deserialize(deserializer)?;
                    Ok(match value.get(#tag).and_then(::serde_json::Value::as_str) {
                        #(#arms,)*
                        _ => Self::Unrecognised(value),
                    })
                }
            }
        });
    }
    types.extend(implementations);
    Ok(())
}

const REFUSALS: [&str; 3] = ["longer than", "shorter than", "doesn't match pattern"];

fn string_newtype(item: &syn::Item) -> Option<syn::Ident> {
    let syn::Item::Struct(declared) = item else {
        return None;
    };
    let syn::Fields::Unnamed(fields) = &declared.fields else {
        return None;
    };
    let mut fields = fields.unnamed.iter();
    let (Some(field), None) = (fields.next(), fields.next()) else {
        return None;
    };
    let field_type = &field.ty;
    let string = quote!(::std::string::String).to_string();
    (quote!(#field_type).to_string() == string).then(|| declared.ident.clone())
}

fn named_refusals(tokens: TokenStream, name: &str) -> TokenStream {
    tokens
        .into_iter()
        .map(|tree| match tree {
            proc_macro2::TokenTree::Group(group) => {
                let mut named = proc_macro2::Group::new(group.delimiter(), named_refusals(group.stream(), name));
                named.set_span(group.span());
                proc_macro2::TokenTree::Group(named)
            }
            proc_macro2::TokenTree::Literal(literal) => match syn::parse_str::<syn::LitStr>(&literal.to_string()) {
                Ok(text) if REFUSALS.iter().any(|refusal| text.value().starts_with(refusal)) => {
                    proc_macro2::TokenTree::Literal(proc_macro2::Literal::string(&format!("{name}: {}", text.value())))
                }
                _ => proc_macro2::TokenTree::Literal(literal),
            },
            other => other,
        })
        .collect()
}

fn string_access(name: &syn::Ident) -> Vec<syn::Item> {
    vec![
        syn::parse_quote! {
            impl #name {
                pub fn as_str(&self) -> &str {
                    &self.0
                }
            }
        },
        syn::parse_quote! {
            impl ::std::convert::AsRef<str> for #name {
                fn as_ref(&self) -> &str {
                    &self.0
                }
            }
        },
        syn::parse_quote! {
            impl ::std::fmt::Display for #name {
                fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                    f.write_str(&self.0)
                }
            }
        },
        syn::parse_quote! {
            impl ::std::convert::AsRef<::std::ffi::OsStr> for #name {
                fn as_ref(&self) -> &::std::ffi::OsStr {
                    self.0.as_ref()
                }
            }
        },
    ]
}

fn string_newtypes(types: &mut Vec<syn::Item>) -> Result<(), String> {
    let names: Vec<syn::Ident> = types.iter().filter_map(string_newtype).collect();
    let newtype_of = |implemented: &syn::ItemImpl| {
        names
            .iter()
            .find(|name| matches!(&*implemented.self_ty, syn::Type::Path(path) if path.path.is_ident(*name)))
            .cloned()
    };
    let mut kept = Vec::with_capacity(types.len());
    for item in types.drain(..) {
        let syn::Item::Impl(implemented) = &item else {
            kept.push(item);
            continue;
        };
        let Some(name) = newtype_of(implemented) else {
            kept.push(item);
            continue;
        };
        let name = name.to_string();
        if implements(implemented, &name, "FromStr") {
            let renamed = named_refusals(quote!(#implemented), &name);
            kept.push(syn::parse2(renamed).map_err(|e| format!("renaming the {name} refusals: {e}"))?);
            continue;
        }
        kept.push(item);
    }
    for name in &names {
        let at = kept
            .iter()
            .position(|item| string_newtype(item).as_ref() == Some(name))
            .ok_or_else(|| format!("the {name} newtype went missing while adding its string access"))?;
        kept.splice((at + 1)..=at, string_access(name));
    }
    *types = kept;
    Ok(())
}

fn unrecognised_predicates(types: &mut Vec<syn::Item>) {
    let implementations: Vec<syn::Item> = types
        .iter()
        .filter_map(|item| match item {
            syn::Item::Struct(declared) => {
                let name = &declared.ident;
                let fields = declared.fields.members();
                Some(syn::parse_quote!(fields_contain_unrecognised!(#name, #(#fields),*);))
            }
            syn::Item::Enum(declared) => {
                let name = &declared.ident;
                let (units, payloads): (Vec<_>, Vec<_>) = declared
                    .variants
                    .iter()
                    .filter(|variant| variant.ident != "Unrecognised")
                    .partition(|variant| matches!(variant.fields, syn::Fields::Unit));
                let units = units.iter().map(|variant| &variant.ident);
                let payloads = payloads.iter().map(|variant| &variant.ident);
                Some(syn::parse_quote!(unrecognised_union!(#name, [#(#payloads),*], [#(#units),*]);))
            }
            _ => None,
        })
        .collect();
    types.extend(implementations);
}
