//! JavaScript and TypeScript through a real parser, so that the meaning stays.
use crate::calculate::common::tr;
use oxc::{
    allocator::Allocator,
    codegen::{Codegen, CodegenOptions, CommentOptions},
    minifier::{CompressOptions, MangleOptions, Minifier, MinifierOptions},
    parser::Parser,
    semantic::SemanticBuilder,
    span::SourceType,
    transformer::{TransformOptions, Transformer},
};
use std::path::Path;

#[derive(Clone, Copy, PartialEq)]
pub enum Work {
    Format,
    Minify,
    /// Removes types.
    Strip,
}

pub fn run(source: &str, work: Work, en: bool) -> Result<String, String> {
    let types = work == Work::Strip || work == Work::Format;
    // A module first, older scripts may use words that modules forbid.
    let kinds: &[&str] = if types { &["a.js", "a.cjs", "a.ts", "a.tsx"] } else { &["a.js", "a.cjs"] };
    let kinds: Vec<&str> = if work == Work::Strip { vec!["a.ts", "a.tsx"] } else { kinds.to_vec() };
    let mut first = None;
    for name in kinds {
        match one(source, name, work) {
            Ok(done) => return Ok(done),
            Err(why) => {
                first.get_or_insert(why);
            }
        }
    }
    Err(format!("{}\n{}", tr(en, "Kód má chybu, nic jsem neměnil.", "The code has an error, nothing was changed."), first.unwrap_or_default()))
}

fn one(source: &str, name: &str, work: Work) -> Result<String, String> {
    let allocator = Allocator::default();
    let kind = SourceType::from_path(name).map_err(|e| e.to_string())?;
    let parsed = Parser::new(&allocator, source, kind).parse();
    if !parsed.diagnostics.is_empty() {
        let why = parsed.diagnostics.into_iter().next();
        return Err(why.map(|e| format!("{:?}", e.with_source_code(source.to_owned()))).unwrap_or_default());
    }
    let mut program = parsed.program;
    let mut options = CodegenOptions::default();
    if work == Work::Strip {
        let scoping = SemanticBuilder::new().with_enum_eval(true).build(&program).semantic.into_scoping();
        let done = Transformer::new(&allocator, Path::new(name), &TransformOptions::default()).build_with_scoping(scoping, &mut program);
        if let Some(e) = done.diagnostics.into_iter().next() {
            return Err(e.to_string());
        }
    }
    if work == Work::Minify {
        options.minify = true;
        options.comments = CommentOptions::disabled();
        let rules = MinifierOptions { mangle: Some(MangleOptions::default()), compress: Some(CompressOptions::safest()), ..Default::default() };
        let done = Minifier::new(rules).minify(&allocator, &mut program);
        return Ok(Codegen::new().with_options(options).with_scoping(done.scoping).build(&program).code);
    }
    Ok(Codegen::new().with_options(options).build(&program).code)
}
