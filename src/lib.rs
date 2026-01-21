use proc_macro::TokenStream;
use quote::quote;
use syn::{parse_macro_input, Data, DeriveInput, Fields, GenericArgument, PathArguments, Type};

#[proc_macro_derive(Builder, attributes(builder))]
pub fn derive(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);

    match make_builder(input) {
        Ok(tokens) => tokens,
        Err(err) => err.to_compile_error().into(),
    }
}

fn make_builder(input: DeriveInput) -> syn::Result<TokenStream> {
    let name = &input.ident;
    let builder_name = syn::Ident::new(&format!("{}Builder", name), name.span());

    let fields = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(fields) => &fields.named,
            _ => {
                return Err(syn::Error::new_spanned(
                    name,
                    "only works with named fields",
                ))
            }
        },
        _ => return Err(syn::Error::new_spanned(name, "only works with structs")),
    };

    let builder_fields = fields
        .iter()
        .map(|f| {
            let fname = &f.ident;
            let ftype = &f.ty;

            if is_option(ftype) {
                Ok(quote! { #fname: #ftype })
            } else if has_each_attr(f)? {
                if get_vec_inner(ftype).is_some() {
                    Ok(quote! { #fname: #ftype })
                } else {
                    Err(syn::Error::new_spanned(f, "each only works with Vec"))
                }
            } else {
                Ok(quote! { #fname: ::std::option::Option<#ftype> })
            }
        })
        .collect::<syn::Result<Vec<_>>>()?;

    let inits = fields
        .iter()
        .map(|f| {
            let fname = &f.ident;

            if has_each_attr(f)? {
                Ok(quote! { #fname: ::std::vec::Vec::new() })
            } else {
                Ok(quote! { #fname: ::std::option::Option::None })
            }
        })
        .collect::<syn::Result<Vec<_>>>()?;

    let setters = fields
        .iter()
        .map(|f| {
            let fname = &f.ident;
            let ftype = &f.ty;

            if let Some(each_name) = get_each_attr(f)? {
                let method_name = syn::Ident::new(&each_name, get_span(f));
                if let Some(inner) = get_vec_inner(ftype) {
                    Ok(quote! {
                        fn #method_name(&mut self, #method_name: #inner) -> &mut Self {
                            self.#fname.push(#method_name);
                            self
                        }
                    })
                } else {
                    Err(syn::Error::new_spanned(f, "each only works with Vec"))
                }
            } else if is_option(ftype) {
                if let Some(inner) = get_option_inner(ftype) {
                    Ok(quote! {
                        fn #fname(&mut self, #fname: #inner) -> &mut Self {
                            self.#fname = ::std::option::Option::Some(#fname);
                            self
                        }
                    })
                } else {
                    Ok(quote! {
                        fn #fname(&mut self, #fname: #ftype) -> &mut Self {
                            self.#fname = #fname;
                            self
                        }
                    })
                }
            } else {
                Ok(quote! {
                    fn #fname(&mut self, #fname: #ftype) -> &mut Self {
                        self.#fname = ::std::option::Option::Some(#fname);
                        self
                    }
                })
            }
        })
        .collect::<syn::Result<Vec<_>>>()?;

    let build_fields = fields
        .iter()
        .map(|f| {
            let fname = &f.ident;
            let ftype = &f.ty;

            if is_option(ftype) {
                Ok(quote! { #fname: self.#fname.clone() })
            } else if has_each_attr(f)? {
                Ok(quote! { #fname: self.#fname.clone() })
            } else {
                let err = format!("field {} is not set", fname.as_ref().unwrap());
                Ok(quote! {
                    #fname: self.#fname.clone().ok_or(#err)?
                })
            }
        })
        .collect::<syn::Result<Vec<_>>>()?;

    let output = quote! {
        impl #name {
            pub fn builder() -> #builder_name {
                #builder_name {
                    #(#inits),*
                }
            }
        }

        pub struct #builder_name {
            #(#builder_fields),*
        }

        impl #builder_name {
            #(#setters)*

            pub fn build(&mut self) -> ::std::result::Result<#name, ::std::boxed::Box<dyn ::std::error::Error>> {
                ::std::result::Result::Ok(#name {
                    #(#build_fields),*
                })
            }
        }
    };

    Ok(TokenStream::from(output))
}

fn is_option(ty: &Type) -> bool {
    if let Type::Path(type_path) = ty {
        if let Some(seg) = type_path.path.segments.last() {
            return seg.ident == "Option";
        }
    }
    false
}

fn get_option_inner(ty: &Type) -> Option<&Type> {
    if let Type::Path(type_path) = ty {
        if let Some(seg) = type_path.path.segments.last() {
            if seg.ident == "Option" {
                if let PathArguments::AngleBracketed(args) = &seg.arguments {
                    if let Some(GenericArgument::Type(inner)) = args.args.first() {
                        return Some(inner);
                    }
                }
            }
        }
    }
    None
}

fn get_vec_inner(ty: &Type) -> Option<&Type> {
    if let Type::Path(type_path) = ty {
        if let Some(seg) = type_path.path.segments.last() {
            if seg.ident == "Vec" {
                if let PathArguments::AngleBracketed(args) = &seg.arguments {
                    if let Some(GenericArgument::Type(inner)) = args.args.first() {
                        return Some(inner);
                    }
                }
            }
        }
    }
    None
}

fn has_each_attr(field: &syn::Field) -> syn::Result<bool> {
    Ok(get_each_attr(field)?.is_some())
}

fn get_each_attr(field: &syn::Field) -> syn::Result<Option<String>> {
    for attr in &field.attrs {
        if attr.path.is_ident("builder") {
            let tokens = attr.tokens.to_string();
            let content = tokens.trim_start_matches('(').trim_end_matches(')').trim();

            if content.starts_with("each =") {
                let val = content.trim_start_matches("each =").trim();
                let val = val.trim_matches('"');
                return Ok(Some(val.to_string()));
            } else if !content.is_empty() {
                let meta = attr.parse_meta()?;
                return Err(syn::Error::new_spanned(
                    meta,
                    "expected `builder(each = \"...\")`",
                ));
            }
        }
    }
    Ok(None)
}

fn get_span(field: &syn::Field) -> proc_macro2::Span {
    field.ident.as_ref().unwrap().span()
}
