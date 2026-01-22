use proc_macro::TokenStream;
use quote::quote;
use syn::{DeriveInput, Field, Meta, Type};

#[proc_macro_derive(Builder, attributes(builder))]
pub fn derive(input: TokenStream) -> TokenStream {
    let ast: DeriveInput = syn::parse(input).unwrap();
    match impl_builder_macro(ast) {
        Ok(tokens) => tokens.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

fn impl_builder_macro(input: DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let struct_name = &input.ident;
    let builder_name = quote::format_ident!("{}Builder", struct_name);

    let fields = match input.data {
        syn::Data::Struct(syn::DataStruct {
            fields: syn::Fields::Named(fields),
            ..
        }) => fields.named,
        _ => panic!("Builder can only be derived for structs with named fields"),
    };

    let mut builder_fields = proc_macro2::TokenStream::new();
    let mut builder_init_fields = proc_macro2::TokenStream::new();
    let mut setter_methods = proc_macro2::TokenStream::new();
    let mut build_assignments = proc_macro2::TokenStream::new();

    for field in fields.iter() {
        let field_name = field.ident.as_ref().unwrap();
        let field_type = &field.ty;

        let is_option = is_option_type(field_type);

        // Check for each attributes
        let builder_attr = get_builder_attribute(field)?;
        let has_each = builder_attr.is_some();

        // Generating builder field
        let builder_field_type = if is_option || has_each {
            quote! { #field_type }
        } else {
            quote! { ::std::option::Option<#field_type> }
        };

        builder_fields.extend(quote! {
            #field_name: #builder_field_type,
        });

        let init_value = if has_each {
            quote! { ::std::vec::Vec::new() }
        } else {
            quote! { ::std::option::Option::None }
        };

        builder_init_fields.extend(quote! {
            #field_name: #init_value,
        });

        // Generating setter methods
        if let Some(each) = builder_attr {
            let each_ident = syn::Ident::new(&each, field_name.span());

            // eacha attributes - extracting Vec<T>
            if let Some(vec_type) = extract_vec_type(field_type) {
                setter_methods.extend(quote! {
                    pub fn #each_ident(&mut self, item: #vec_type) -> &mut Self {
                        self.#field_name.push(item);
                        self
                    }
                });
            }
        } else {
            let setter_method = if is_option {
                if let Some(inner_type) = extract_option_type(field_type) {
                    quote! {
                        pub fn #field_name(&mut self, #field_name: #inner_type) -> &mut Self {
                            self.#field_name = ::std::option::Option::Some(#field_name);
                            self
                        }
                    }
                } else {
                    quote! {
                        pub fn #field_name(&mut self, #field_name: #field_type) -> &mut Self {
                            self.#field_name = #field_name;
                            self
                        }
                    }
                }
            } else {
                quote! {
                    pub fn #field_name(&mut self, #field_name: #field_type) -> &mut Self {
                        self.#field_name = ::std::option::Option::Some(#field_name);
                        self
                    }
                }
            };
            setter_methods.extend(setter_method);
        }

        //build method validation
        if has_each {
            build_assignments.extend(quote! {
                #field_name: self.#field_name.clone(),
            });
        } else if is_option {
            build_assignments.extend(quote! {
                #field_name: self.#field_name.take(),
            });
        } else {
            build_assignments.extend(quote! {
                #field_name: self.#field_name.take().ok_or(concat!(stringify!(#field_name), " is not set"))?,
            });
        }
    }

    let generated = quote! {
        pub struct #builder_name {
            #builder_fields
        }

        impl #struct_name {
            pub fn builder() -> #builder_name {
                #builder_name {
                    #builder_init_fields
                }
            }
        }

        impl #builder_name {
            #setter_methods

            pub fn build(&mut self) -> ::std::result::Result<#struct_name, ::std::boxed::Box<dyn ::std::error::Error>> {
                ::std::result::Result::Ok(#struct_name {
                    #build_assignments
                })
            }
        }
    };

    Ok(generated)
}

fn is_option_type(ty: &Type) -> bool {
    if let Type::Path(type_path) = ty {
        if let Some(segment) = type_path.path.segments.last() {
            return segment.ident == "Option";
        }
    }
    false
}

fn extract_option_type(ty: &Type) -> Option<Type> {
    if let Type::Path(type_path) = ty {
        if let Some(segment) = type_path.path.segments.last() {
            if segment.ident == "Option" {
                if let syn::PathArguments::AngleBracketed(args) = &segment.arguments {
                    if let Some(syn::GenericArgument::Type(inner_type)) = args.args.first() {
                        return Some(inner_type.clone());
                    }
                }
            }
        }
    }
    None
}

fn extract_vec_type(ty: &Type) -> Option<Type> {
    if let Type::Path(type_path) = ty {
        if let Some(segment) = type_path.path.segments.first() {
            if segment.ident == "Vec" {
                if let syn::PathArguments::AngleBracketed(args) = &segment.arguments {
                    if let Some(syn::GenericArgument::Type(inner_type)) = args.args.first() {
                        return Some(inner_type.clone());
                    }
                }
            }
        }
    }
    None
}

fn get_builder_attribute(field: &Field) -> syn::Result<Option<String>> {
    for attr in field.attrs.iter() {
        if attr.path.is_ident("builder") {
            if let Ok(Meta::List(meta_list)) = attr.parse_meta() {
                let mut nested_iter = meta_list.nested.iter();

                let first = nested_iter.next();
                let key_str = if let Some(syn::NestedMeta::Meta(Meta::NameValue(nv))) = first {
                    if nv.path.is_ident("each") {
                        if let syn::Lit::Str(lit_str) = &nv.lit {
                            Some(lit_str.value())
                        } else {
                            None
                        }
                    } else {
                        return Err(syn::Error::new_spanned(
                            &meta_list,
                            "expected `builder(each = \"...\")`",
                        ));
                    }
                } else {
                    return Err(syn::Error::new_spanned(
                        &meta_list,
                        "expected `builder(each = \"...\")`",
                    ));
                };

                return Ok(key_str);
            } else {
                return Err(syn::Error::new_spanned(
                    attr,
                    "expected `builder(each = \"...\")`",
                ));
            }
        }
    }
    Ok(None)
}
