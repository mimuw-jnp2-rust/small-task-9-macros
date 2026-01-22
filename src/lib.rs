use proc_macro::TokenStream;
use quote::format_ident;
use quote::quote;

fn is_vec(ty: &syn::Type) -> bool {
    if let syn::Type::Path(type_path) = ty {
        if let Some(segment) = type_path.path.segments.first() {
            return segment.ident == "Vec";
        }
    }
    false
}

fn is_option(ty: &syn::Type) -> bool {
    if let syn::Type::Path(type_path) = ty {
        if let Some(segment) = type_path.path.segments.first() {
            return segment.ident == "Option";
        }
    }
    false
}

fn option_inner_type(ty: &syn::Type) -> Option<&syn::Type> {
    let syn::Type::Path(type_path) = ty else {
        return None;
    };
    let segment = type_path.path.segments.first()?;
    if segment.ident != "Option" {
        return None;
    }
    let syn::PathArguments::AngleBracketed(args) = &segment.arguments else {
        return None;
    };
    match args.args.first()? {
        syn::GenericArgument::Type(inner) => Some(inner),
        _ => None,
    }
}

fn vec_inner_type(ty: &syn::Type) -> Option<&syn::Type> {
    let syn::Type::Path(type_path) = ty else {
        return None;
    };
    let segment = type_path.path.segments.first()?;
    if segment.ident != "Vec" {
        return None;
    }
    let syn::PathArguments::AngleBracketed(args) = &segment.arguments else {
        return None;
    };
    match args.args.first()? {
        syn::GenericArgument::Type(inner) => Some(inner),
        _ => None,
    }
}

fn builder_each_name(attrs: &[syn::Attribute]) -> Result<Option<syn::Ident>, syn::Error> {
    for attr in attrs {
        if !attr.path.is_ident("builder") {
            continue;
        }

        let meta = attr.parse_meta()?;

        match meta {
            syn::Meta::List(meta_list) => {
                if meta_list.nested.len() != 1 {
                    return Err(syn::Error::new_spanned(
                        meta_list,
                        "expected `builder(each = \"...\")`",
                    ));
                }

                match meta_list.nested.first().unwrap() {
                    syn::NestedMeta::Meta(syn::Meta::NameValue(nv)) => {
                        if !nv.path.is_ident("each") {
                            return Err(syn::Error::new_spanned(
                                meta_list,
                                "expected `builder(each = \"...\")`",
                            ));
                        }

                        match &nv.lit {
                            syn::Lit::Str(lit) => {
                                return Ok(Some(format_ident!("{}", lit.value())));
                            }
                            _ => {
                                return Err(syn::Error::new_spanned(
                                    &nv.lit,
                                    "expected string literal",
                                ));
                            }
                        }
                    }
                    other => {
                        return Err(syn::Error::new_spanned(
                            other,
                            "expected `builder(each = \"...\")`",
                        ));
                    }
                }
            }

            _ => {
                return Err(syn::Error::new_spanned(
                    meta,
                    "expected `builder(each = \"...\")`",
                ));
            }
        }
    }

    Ok(None)
}

#[proc_macro_derive(Builder, attributes(builder))]
pub fn derive(input: TokenStream) -> TokenStream {
    let input = syn::parse_macro_input!(input as syn::DeriveInput);
    let mut errors = std::vec::Vec::new();

    let struct_name = &input.ident;

    let fields = match &input.data {
        syn::Data::Struct(data) => match &data.fields {
            syn::Fields::Named(fields) => &fields.named,
            _ => {
                return syn::Error::new_spanned(&data.fields, "Only named fields")
                    .to_compile_error()
                    .into();
            }
        },
        _ => {
            return syn::Error::new_spanned(&input, "Not a struct")
                .to_compile_error()
                .into();
        }
    };

    let builder_name = format_ident!("{}Builder", struct_name);

    let builder_fields = fields.iter().map(|field| {
        let name = &field.ident;
        let ty = &field.ty;

        if is_vec(ty) || is_option(ty) {
            quote! {
                #name: #ty
            }
        } else {
            quote! {
                #name: std::option::Option<#ty>
            }
        }
    });

    let builder_inits = fields.iter().map(|field| {
        let name = &field.ident;
        let ty = &field.ty;

        if is_vec(ty) {
            quote! {
                #name: Vec::new()
            }
        } else {
            quote! {
                #name: std::option::Option::None
            }
        }
    });

    let field_setters = fields.iter().map(|field| {
        let name = &field.ident;
        let ty = &field.ty;

        let each_name = match builder_each_name(&field.attrs) {
            Ok(v) => v,
            Err(e) => {
                errors.push(e);
                None
            }
        };

        if let Some(inner_ty) = vec_inner_type(ty) {
            if let Some(each_name) = each_name {
                quote! {
                    pub fn #each_name(&mut self, #each_name: #inner_ty) -> &mut Self {
                        self.#name.push(#each_name);
                        self
                    }
                }
            } else {
                quote! {
                    pub fn #name(&mut self, #name: #ty) -> &mut Self {
                        self.#name = #name;
                        self
                    }
                }
            }
        } else if let Some(inner_ty) = option_inner_type(ty) {
            quote! {
                pub fn #name(&mut self, #name: #inner_ty) -> &mut Self {
                    self.#name = std::option::Option::Some(#name);
                    self
                }
            }
        } else {
            quote! {
                pub fn #name(&mut self, #name: #ty) -> &mut Self {
                    self.#name = std::option::Option::Some(#name);
                    self
                }
            }
        }
    });

    let field_checkers = fields.iter().map(|field| {
        let name = &field.ident;
        let ty = &field.ty;

        if is_vec(ty) || is_option(ty) { // is option == true if was option in original struct
            quote! {
                #name: self.#name.clone()
            }
        } else {
            quote! {
                #name: self.#name.clone().ok_or_else(|| {std::boxed::Box::<dyn std::error::Error>::from
                                                    (concat!(stringify!(#name), " missing"))})?
            }
        }
    });

    let builder_impl = quote! {
        impl #struct_name {
            pub fn builder() -> #builder_name {
                #builder_name {
                    #( #builder_inits, )*
                }
            }
        }
    };

    let field_builders = quote! {
        impl #builder_name {
            #( #field_setters )*
        }
    };

    let builder_checker = quote! {
        impl #builder_name {
            pub fn build(&mut self) -> std::result::Result<#struct_name,std::boxed::Box<dyn std::error::Error>>{
                std::result::Result::Ok(#struct_name {
                    #( #field_checkers, )*
                })
            }
        }
    };

    let compile_errors = errors.iter().map(syn::Error::to_compile_error);

    let expanded = quote! {
        #( #compile_errors )*

        pub struct #builder_name {
            #( #builder_fields, )*
        }

        #builder_impl

        #field_builders

        #builder_checker
    };

    expanded.into()
}
