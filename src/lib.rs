use proc_macro::{Delimiter, Group, TokenStream, TokenTree};

#[proc_macro_derive(Builder, attributes(builder))]
pub fn derive(input: TokenStream) -> TokenStream {
    let input_tokens: Vec<TokenTree> = input.into_iter().collect();
    let mut i = 0;
    let mut struct_name = String::new();

    while i < input_tokens.len() {
        if let TokenTree::Ident(ref ident) = input_tokens[i] {
            if ident.to_string() == "struct" {
                if let Some(TokenTree::Ident(ref name)) = input_tokens.get(i + 1) {
                    struct_name = name.to_string();
                }
                break;
            }
        }
        i += 1;
    }

    struct Field {
        name: String,
        ty: String,
        inner_ty: String,
        is_optional: bool,
        each_name: Option<String>,
    }
    let mut fields = Vec::new();

    let mut struct_body_tokens = Vec::new();
    for token in &input_tokens {
        if let TokenTree::Group(ref group) = token {
            if group.delimiter() == Delimiter::Brace {
                struct_body_tokens = group.stream().into_iter().collect();
                break;
            }
        }
    }

    let mut j = 0;
    while j < struct_body_tokens.len() {
        let mut pending_each_name = None;
        while j < struct_body_tokens.len() {
            match &struct_body_tokens[j] {
                TokenTree::Punct(p) if p.as_char() == '#' => {
                    if let Some(TokenTree::Group(g)) = struct_body_tokens.get(j + 1) {
                        if g.delimiter() == Delimiter::Bracket {
                            let g_stream: Vec<TokenTree> = g.stream().into_iter().collect();

                            if let Some(TokenTree::Ident(id)) = g_stream.first() {
                                if id.to_string() == "builder" {
                                    if let Some(TokenTree::Group(inner)) = g_stream.get(1) {
                                        let mut i_stream = inner.stream().into_iter();

                                        if let Some(TokenTree::Ident(key)) = i_stream.next() {
                                            if key.to_string() == "each" {
                                                let _eq = i_stream.next();
                                                if let Some(TokenTree::Literal(lit)) =
                                                    i_stream.next()
                                                {
                                                    let s = lit.to_string();
                                                    let val = s.trim_matches('"').to_string();
                                                    pending_each_name = Some(val);
                                                }
                                            } else {
                                                let err_msg = "expected `builder(each = \"...\")`";
                                                let mut error_tokens = TokenStream::new();

                                                let path = "::core::compile_error!";
                                                let parts = path.parse::<TokenStream>().unwrap();
                                                for mut t in parts {
                                                    t.set_span(id.span());
                                                    error_tokens.extend(std::iter::once(t));
                                                }

                                                let mut lit = proc_macro::Literal::string(err_msg);
                                                lit.set_span(id.span());
                                                let mut group = Group::new(
                                                    Delimiter::Parenthesis,
                                                    TokenStream::from(TokenTree::Literal(lit)),
                                                );
                                                group.set_span(id.span());
                                                error_tokens.extend(std::iter::once(
                                                    TokenTree::Group(group),
                                                ));

                                                let mut semi = ";"
                                                    .parse::<TokenStream>()
                                                    .unwrap()
                                                    .into_iter()
                                                    .next()
                                                    .unwrap();
                                                semi.set_span(id.span());
                                                error_tokens.extend(std::iter::once(semi));

                                                return error_tokens;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    j += 2;
                }
                _ => break,
            }
        }

        if j >= struct_body_tokens.len() {
            break;
        }

        if let TokenTree::Ident(ref id) = struct_body_tokens[j] {
            if id.to_string() == "pub" {
                j += 1;
            }
        }

        let name = if let TokenTree::Ident(ref id) = struct_body_tokens[j] {
            id.to_string()
        } else {
            j += 1;
            continue;
        };
        j += 1;

        while j < struct_body_tokens.len() {
            if let TokenTree::Punct(ref p) = struct_body_tokens[j] {
                if p.as_char() == ':' {
                    j += 1;
                    break;
                }
            }
            j += 1;
        }

        let mut type_tokens = Vec::new();
        let mut depth = 0;
        while j < struct_body_tokens.len() {
            let token = &struct_body_tokens[j];
            let is_comma = if let TokenTree::Punct(ref p) = token {
                p.as_char() == ','
            } else {
                false
            };
            let is_open = if let TokenTree::Punct(ref p) = token {
                p.as_char() == '<'
            } else {
                false
            };
            let is_close = if let TokenTree::Punct(ref p) = token {
                p.as_char() == '>'
            } else {
                false
            };

            if is_comma && depth == 0 {
                j += 1;
                break;
            }
            if is_open {
                depth += 1;
            }
            if is_close {
                depth -= 1;
            }

            type_tokens.push(token.clone());
            j += 1;
        }

        fn stringify(tokens: &[TokenTree]) -> String {
            tokens
                .iter()
                .map(|t| t.to_string())
                .collect::<Vec<_>>()
                .join(" ")
        }

        let ty = stringify(&type_tokens);
        let mut inner_ty = ty.clone();
        let mut is_optional = false;

        if !type_tokens.is_empty() {
            if let TokenTree::Ident(ref id) = type_tokens[0] {
                let type_name = id.to_string();
                if (type_name == "Option" || type_name == "Vec") && type_tokens.len() >= 3 {
                    inner_ty = stringify(&type_tokens[2..type_tokens.len() - 1]);
                    if type_name == "Option" {
                        is_optional = true;
                    }
                }
            }
        }

        fields.push(Field {
            name,
            ty,
            inner_ty,
            is_optional,
            each_name: pending_each_name,
        });
    }

    let builder_name = format!("{}Builder", struct_name);

    let builder_fields = fields
        .iter()
        .map(|f| format!("{}: std::option::Option<{}>", f.name, f.ty))
        .collect::<Vec<_>>()
        .join(",\n");

    let builder_init = fields
        .iter()
        .map(|f| {
            if f.each_name.is_some() {
                format!(
                    "{}: std::option::Option::Some(std::vec::Vec::new())",
                    f.name
                )
            } else {
                format!("{}: std::option::Option::None", f.name)
            }
        })
        .collect::<Vec<_>>()
        .join(",\n");

    let setters = fields
        .iter()
        .map(|f| {
            let mut methods = String::new();
            if let Some(ref each) = f.each_name {
                methods.push_str(&format!(
                    "fn {each}(&mut self, item: {inner}) -> &mut Self {{
                    self.{name}.as_mut().unwrap().push(item);
                    self
                }}",
                    each = each,
                    inner = f.inner_ty,
                    name = f.name
                ));
            }
            if f.each_name.as_ref() != Some(&f.name) {
                let arg_type = if f.is_optional { &f.inner_ty } else { &f.ty };
                let val_wrapper = if f.is_optional {
                    format!("std::option::Option::Some({})", f.name)
                } else {
                    f.name.clone()
                };
                methods.push_str(&format!(
                    "fn {name}(&mut self, {name}: {ty}) -> &mut Self {{
                    self.{name} = std::option::Option::Some({val});
                    self
                }}",
                    name = f.name,
                    ty = arg_type,
                    val = val_wrapper
                ));
            }
            methods
        })
        .collect::<Vec<_>>()
        .join("\n");

    let build_checks = fields.iter().map(|f| {
        if f.is_optional {
            format!("let {name} = self.{name}.clone().flatten();", name = f.name)
        } else if f.each_name.is_some() {
             format!("let {name} = self.{name}.clone().unwrap();", name = f.name)
        } else {
            format!("let {name} = self.{name}.clone().ok_or(\"Field not set: {name}\".to_string())?;", name = f.name)
        }
    }).collect::<Vec<_>>().join("\n");

    let build_assign = fields
        .iter()
        .map(|f| format!("{}: {}", f.name, f.name))
        .collect::<Vec<_>>()
        .join(",\n");

    let expanded = format!(
        "
        pub struct {builder_name} {{
            {builder_fields}
        }}

        impl {struct_name} {{
            pub fn builder() -> {builder_name} {{
                {builder_name} {{
                    {builder_init}
                }}
            }}
        }}

        impl {builder_name} {{
            {setters}

            pub fn build(&mut self) -> std::result::Result<{struct_name}, std::boxed::Box<dyn std::error::Error>> {{
                {build_checks}
                std::result::Result::Ok({struct_name} {{
                    {build_assign}
                }})
            }}
        }}
        ",
        builder_name = builder_name,
        struct_name = struct_name,
        builder_fields = builder_fields,
        builder_init = builder_init,
        setters = setters,
        build_checks = build_checks,
        build_assign = build_assign
    );

    expanded.parse().expect("Generated invalid Rust code")
}
