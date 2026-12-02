//! `compiled!`: checks a folder of rule files while the application compiles, and builds them into
//! the binary. Use it through the `scrusted-yaml-laravel` crate, which re-exports it.

use proc_macro2::TokenStream;
use quote::quote;
use scrusted_yaml::{DiskFiles, Files, MemoryFiles, ScrustedYaml, placeholder};
use std::path::Path;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Ident, LitStr, Token, bracketed};

/// Checks every rule file in a folder and builds the files into the binary.
///
/// ```ignore
/// scrusted_yaml_laravel::compiled!("config")
/// scrusted_yaml_laravel::compiled!("config", markers = ["job"], computed = ["notify"], strict)
/// ```
///
/// The folder is relative to the crate's `Cargo.toml`. The files go through the same checks as
/// when the server loads them: parse, validate, the files they import, and their `$tests`. A file
/// that does not pass fails the build with its problems, `file:line` first. `markers` names the
/// markers the application registers, `computed` its computed markers, and `strict` makes a
/// warning fail the build too.
#[proc_macro]
pub fn compiled(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let request = syn::parse_macro_input!(input as Request);
    let span = request.folder.span();
    match request.expand(Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default())) {
        Ok(tokens) => tokens.into(),
        Err(message) => syn::Error::new(span, message).to_compile_error().into(),
    }
}

/// What `compiled!` was asked for.
struct Request {
    folder: LitStr,
    markers: Vec<String>,
    computed: Vec<String>,
    strict: bool,
}

impl Parse for Request {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let folder: LitStr = input.parse()?;
        let mut request = Request { folder, markers: Vec::new(), computed: Vec::new(), strict: false };
        while input.parse::<Option<Token![,]>>()?.is_some() && !input.is_empty() {
            let name: Ident = input.parse()?;
            match name.to_string().as_str() {
                "strict" => request.strict = true,
                "markers" => request.markers = names(input)?,
                "computed" => request.computed = names(input)?,
                other => {
                    let hint = "use `markers = [..]`, `computed = [..]` or `strict`";
                    return Err(syn::Error::new(name.span(), format!("unknown option `{other}`: {hint}")));
                }
            }
        }
        Ok(request)
    }
}

/// `= ["a", "b"]`, after an option's name.
fn names(input: ParseStream) -> syn::Result<Vec<String>> {
    input.parse::<Token![=]>()?;
    let list;
    bracketed!(list in input);
    Ok(Punctuated::<LitStr, Token![,]>::parse_terminated(&list)?.iter().map(LitStr::value).collect())
}

impl Request {
    /// The files of the folder, checked, as tokens that build a `Compiled`.
    fn expand(&self, manifest_dir: &Path) -> Result<TokenStream, String> {
        let relative = self.folder.value();
        let folder = manifest_dir.join(&relative);
        let files = self.read(&folder, &relative)?;
        self.check(&files, &relative)?;

        let directory = path_text(&folder)?;
        let entries = files
            .iter()
            .map(|(name, _)| path_text(&folder.join(name)).map(|path| quote! { (#name, ::core::include_str!(#path)) }))
            .collect::<Result<Vec<_>, _>>()?;
        let (markers, computed, strict) = (&self.markers, &self.computed, self.strict);
        Ok(quote! {
            {
                static FILES: &[(&str, &str)] = &[#(#entries),*];
                ::scrusted_yaml_laravel::Compiled::__new(#relative, #directory, FILES, &[#(#markers),*], &[#(#computed),*], #strict)
            }
        })
    }

    /// Every rule file under `folder`, by the name the server gives it in live mode.
    fn read(&self, folder: &Path, relative: &str) -> Result<Vec<(String, String)>, String> {
        if !folder.is_dir() {
            return Err(format!("there is no folder `{}` of rule files", folder.display()));
        }
        let disk = DiskFiles::new(folder);
        let names = disk.list().map_err(|e| format!("cannot list `{relative}`: {e}"))?;
        names
            .into_iter()
            .map(|name| match disk.read(&name, None) {
                Ok(Some(source)) => Ok((name, source.text)),
                Ok(None) => Err(format!("`{relative}/{name}` disappeared while compiling")),
                Err(e) => Err(format!("cannot read `{relative}/{name}`: {e}")),
            })
            .collect()
    }

    /// The checks the server runs when it loads the files: parse, validate, imports, `$tests`.
    fn check(&self, files: &[(String, String)], relative: &str) -> Result<(), String> {
        // The functions live in the application; here each marker keeps its value as written.
        let mut builder = ScrustedYaml::builder().files(MemoryFiles::from_pairs(files.iter().cloned()));
        for name in &self.markers {
            let f = placeholder(name);
            builder = builder.marker(name, move |v| f(v));
        }
        for name in &self.computed {
            let f = placeholder(name);
            builder = builder.computed_marker(name, move |v| f(v));
        }
        let library = builder.strict(self.strict).run_tests(true).build().map_err(|e| report(relative, e.problems()))?;
        library.live().map(|_| ()).map_err(|e| report(relative, e.problems()))
    }
}

/// The problems, one per line, each path relative to the crate so an editor can open it.
fn report(relative: &str, problems: &[scrusted_yaml::Problem]) -> String {
    let mut text = format!("the rule files in `{relative}` do not pass their checks:");
    for problem in problems {
        text.push_str(&format!("\n  {relative}/{problem}"));
    }
    text
}

fn path_text(path: &Path) -> Result<String, String> {
    path.to_str().map(str::to_owned).ok_or_else(|| format!("`{}` is not valid UTF-8", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(text: &str) -> Request {
        syn::parse_str(text).expect("parses")
    }

    fn folder(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let path = dir.path().join("config").join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        dir
    }

    #[test]
    fn reads_the_options() {
        let r = request(r#""config", markers = ["job", "sh"], computed = ["notify"], strict"#);
        assert_eq!(r.folder.value(), "config");
        assert_eq!(r.markers, ["job", "sh"]);
        assert_eq!(r.computed, ["notify"]);
        assert!(r.strict);
        assert!(!request(r#""config""#).strict);
        assert!(syn::parse_str::<Request>(r#""config", fast"#).is_err());
    }

    #[test]
    fn builds_every_rule_file_by_its_live_name() {
        let dir = folder(&[("a.yml", "x: 1\n"), ("shop/b.yaml", "y: 2\n"), (".hidden.yml", "z: 3\n"), ("notes.md", "hi")]);
        let tokens = request(r#""config""#).expand(dir.path()).unwrap().to_string();
        assert!(tokens.contains("\"a.yml\""), "{tokens}");
        assert!(tokens.contains("\"shop/b.yaml\""), "{tokens}");
        assert!(!tokens.contains("hidden"), "{tokens}");
        assert!(!tokens.contains("notes.md"), "{tokens}");
        assert!(tokens.contains("include_str"), "the build must follow the files: {tokens}");
    }

    #[test]
    fn a_broken_formula_fails_the_build_at_its_line() {
        let dir = folder(&[("limits.yml", "per_minute: 60\nburst!: per_minute *\n")]);
        let error = request(r#""config""#).expand(dir.path()).unwrap_err();
        assert!(error.contains("config/limits.yml:2"), "{error}");
    }

    #[test]
    fn a_failing_test_fails_the_build() {
        let text = "$vars:\n  plan: {}\nlimit!: if vars.plan = \"pro\" then 100 else 10\n$tests:\n  - about: pro gets 100\n    vars:\n      plan: pro\n    expect:\n      limit: 99\n";
        let dir = folder(&[("limits.yml", text)]);
        let error = request(r#""config""#).expand(dir.path()).unwrap_err();
        assert!(error.contains("pro gets 100"), "{error}");
    }

    #[test]
    fn an_unknown_marker_fails_until_it_is_named() {
        let dir = folder(&[("jobs.yml", "after!job: \"send\"\n")]);
        assert!(request(r#""config""#).expand(dir.path()).is_err());
        request(r#""config", markers = ["job"]"#).expand(dir.path()).unwrap();
    }

    #[test]
    fn imports_between_files_resolve() {
        let dir = folder(&[("base.yml", "rate: 5\n"), ("use.yml", "$import:\n  ./base.yml: base\ntotal!: base.rate * 2\n")]);
        request(r#""config""#).expand(dir.path()).unwrap();
    }

    #[test]
    fn a_missing_folder_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let error = request(r#""rules""#).expand(dir.path()).unwrap_err();
        assert!(error.contains("rules"), "{error}");
    }
}
