use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};
use syn::{
    parse_macro_input, Data, DeriveInput, Field, Fields, GenericArgument, Ident, Lit, Meta,
    NestedMeta, PathArguments, Type,
};

#[proc_macro_derive(Builder, attributes(builder))]
pub fn derive(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match impl_builder(&input) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

fn impl_builder(input: &DeriveInput) -> Result<TokenStream2, syn::Error> {
    let struct_name = &input.ident;
    let builder_name = format_ident!("{}Builder", struct_name);

    let fields = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(fields) => &fields.named,
            _ => {
                return Err(syn::Error::new_spanned(
                    &input.ident,
                    "Builder can only be derived for structs with named fields",
                ))
            }
        },
        _ => {
            return Err(syn::Error::new_spanned(
                &input.ident,
                "Builder can only be derived for structs",
            ))
        }
    };

    let mut builder_fields = Vec::new();
    let mut builder_inits = Vec::new();
    let mut setter_methods = Vec::new();
    let mut build_fields = Vec::new();

    for field in fields {
        let field_name = field
            .ident
            .as_ref()
            .ok_or_else(|| syn::Error::new_spanned(field, "expected named field"))?;
        let field_ty = &field.ty;

        let each_attr = parse_each_attr(field)?;
        let option_inner = option_inner(&field.ty);
        let vec_inner = vec_inner(&field.ty);

        if each_attr.is_some() && vec_inner.is_none() {
            return Err(syn::Error::new_spanned(
                &field.ty,
                "builder(each = \"...\") requires a Vec field",
            ));
        }

        let (builder_ty, builder_init) = if each_attr.is_some() {
            let inner = vec_inner.expect("checked");
            (
                quote! { ::std::vec::Vec<#inner> },
                quote! { ::std::vec::Vec::new() },
            )
        } else if let Some(inner) = option_inner {
            (
                quote! { ::std::option::Option<#inner> },
                quote! { ::std::option::Option::None },
            )
        } else {
            (
                quote! { ::std::option::Option<#field_ty> },
                quote! { ::std::option::Option::None },
            )
        };

        builder_fields.push(quote! { #field_name: #builder_ty });
        builder_inits.push(quote! { #field_name: #builder_init });

        if let Some(each_name) = each_attr {
            let inner = vec_inner.expect("checked");
            let push_method = quote! {
                pub fn #each_name(&mut self, #each_name: #inner) -> &mut Self {
                    self.#field_name.push(#each_name);
                    self
                }
            };
            setter_methods.push(push_method);

            if each_name != *field_name {
                let set_all_method = quote! {
                    pub fn #field_name(&mut self, #field_name: #field_ty) -> &mut Self {
                        self.#field_name = #field_name;
                        self
                    }
                };
                setter_methods.push(set_all_method);
            }

            build_fields.push(quote! {
                #field_name: ::std::mem::take(&mut self.#field_name)
            });
        } else if let Some(inner) = option_inner {
            let method = quote! {
                pub fn #field_name(&mut self, #field_name: #inner) -> &mut Self {
                    self.#field_name = ::std::option::Option::Some(#field_name);
                    self
                }
            };
            setter_methods.push(method);

            build_fields.push(quote! {
                #field_name: self.#field_name.take()
            });
        } else {
            let method = quote! {
                pub fn #field_name(&mut self, #field_name: #field_ty) -> &mut Self {
                    self.#field_name = ::std::option::Option::Some(#field_name);
                    self
                }
            };
            setter_methods.push(method);

            let error_message = format!("{} is not set", field_name);
            build_fields.push(quote! {
                #field_name: match self.#field_name.take() {
                    ::std::option::Option::Some(value) => value,
                    ::std::option::Option::None => {
                        return ::std::result::Result::Err(
                            ::std::boxed::Box::<dyn ::std::error::Error>::from(
                                ::std::string::String::from(#error_message),
                            ),
                        );
                    }
                }
            });
        }
    }

    let expanded = quote! {
        pub struct #builder_name {
            #(#builder_fields,)*
        }

        impl #struct_name {
            pub fn builder() -> #builder_name {
                #builder_name {
                    #(#builder_inits,)*
                }
            }
        }

        impl #builder_name {
            #(#setter_methods)*

            pub fn build(&mut self) -> ::std::result::Result<#struct_name, ::std::boxed::Box<dyn ::std::error::Error>> {
                ::std::result::Result::Ok(#struct_name {
                    #(#build_fields,)*
                })
            }
        }
    };

    Ok(expanded)
}

fn parse_each_attr(field: &Field) -> Result<Option<Ident>, syn::Error> {
    let mut result = None;
    for attr in &field.attrs {
        if !attr.path.is_ident("builder") {
            continue;
        }
        let meta = attr.parse_meta()?;
        match &meta {
            Meta::List(list) => {
                for nested in list.nested.iter() {
                    match nested {
                        NestedMeta::Meta(Meta::NameValue(name_value))
                            if name_value.path.is_ident("each") =>
                        {
                            if let Lit::Str(lit) = &name_value.lit {
                                let ident = Ident::new(&lit.value(), lit.span());
                                if result.is_some() {
                                    return Err(syn::Error::new_spanned(
                                        &meta,
                                        "duplicate `builder(each = \"...\")` attribute",
                                    ));
                                }
                                result = Some(ident);
                            } else {
                                return Err(syn::Error::new_spanned(
                                    &meta,
                                    "expected string literal for `builder(each = \"...\")`",
                                ));
                            }
                        }
                        _ => {
                            return Err(syn::Error::new_spanned(
                                &meta,
                                "expected `builder(each = \"...\")`",
                            ))
                        }
                    }
                }
            }
            _ => {
                return Err(syn::Error::new_spanned(
                    &meta,
                    "expected `builder(each = \"...\")`",
                ))
            }
        }
    }
    Ok(result)
}

fn option_inner(ty: &Type) -> Option<&Type> {
    if let Type::Path(type_path) = ty {
        if type_path.qself.is_some() {
            return None;
        }
        if type_path.path.segments.len() != 1 {
            return None;
        }
        let segment = &type_path.path.segments[0];
        if segment.ident != "Option" {
            return None;
        }
        if let PathArguments::AngleBracketed(args) = &segment.arguments {
            if args.args.len() != 1 {
                return None;
            }
            if let GenericArgument::Type(inner) = &args.args[0] {
                return Some(inner);
            }
        }
    }
    None
}

fn vec_inner(ty: &Type) -> Option<&Type> {
    if let Type::Path(type_path) = ty {
        if type_path.qself.is_some() {
            return None;
        }
        if type_path.path.segments.len() != 1 {
            return None;
        }
        let segment = &type_path.path.segments[0];
        if segment.ident != "Vec" {
            return None;
        }
        if let PathArguments::AngleBracketed(args) = &segment.arguments {
            if args.args.len() != 1 {
                return None;
            }
            if let GenericArgument::Type(inner) = &args.args[0] {
                return Some(inner);
            }
        }
    }
    None
}
