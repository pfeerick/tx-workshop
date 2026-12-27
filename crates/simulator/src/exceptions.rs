// SPDX-License-Identifier: GPL-3.0-or-later

//! Converts a module's exceptions to the current form of WebAssembly.
//!
//! WebAssembly has two forms of exception handling. Compilers have long
//! produced the older one, with `try`, `catch` and `delegate`. Wasmtime only
//! runs the one that was standardised, with `try_table`. Both throw the same
//! way, so only the handlers have to be rewritten.
//!
//! In the older form, handlers are part of the block:
//!
//! ```text
//! try A catch $tag B end
//! ```
//!
//! In the current form, `try_table` jumps out of a block to its handler:
//!
//! ```text
//! block $done
//!   block $handler (result ...the tag's values)
//!     try_table (catch $tag $handler) A end
//!     br $done
//!   end
//!   B
//! end
//! ```
//!
//! `delegate` passes an exception to an outer `try`, skipping those between.
//! That becomes a jump into the outer block, which throws the exception again.

use std::borrow::Cow;
use std::collections::HashMap;

use wasm_encoder::reencode::{self, Reencode};
use wasm_encoder::{BlockType, Catch, Function, Instruction, ValType};
use wasmparser::{CompositeInnerType, FuncType, FunctionBody, Operator, Parser, Payload, TypeRef};

type Error = reencode::Error<String>;

fn unsupported(what: &str) -> Error {
    Error::UserError(what.to_owned())
}

/// Returns the module with its exceptions converted, or unchanged if it doesn't
/// use the older form.
pub fn convert(module: &[u8]) -> Result<Cow<'_, [u8]>, String> {
    convert_module(module).map_err(|error| match error {
        Error::UserError(reason) => reason,
        other => other.to_string(),
    })
}

fn convert_module(module: &[u8]) -> Result<Cow<'_, [u8]>, Error> {
    let Some(mut converter) = Converter::new(module)? else {
        return Ok(Cow::Borrowed(module));
    };
    let mut converted = wasm_encoder::Module::new();
    converter.parse_core_module(&mut converted, Parser::new(0), module)?;
    Ok(Cow::Owned(converted.finish()))
}

/// What has to be known about a `try` before writing its first instruction.
#[derive(Default)]
struct Try {
    /// The tag of each handler, or `None` for one that catches everything.
    handlers: Vec<Option<u32>>,
    /// A handler throws the exception again, so it needs to be kept.
    rethrown: bool,
    delegate: Option<Delegate>,
    /// Inner blocks delegate to this one, past others.
    is_target: bool,
}

#[derive(Clone, Copy)]
enum Delegate {
    /// To the next handler outwards, where the exception goes anyway.
    Next,
    Try(usize),
    Caller,
}

#[derive(Default)]
struct Plan {
    /// In the order in which they start.
    tries: Vec<Try>,
    /// Inner blocks delegate to the function's caller, past other handlers.
    delegates_to_caller: bool,
}

impl Plan {
    fn new(body: &FunctionBody<'_>) -> Result<Self, Error> {
        #[derive(Clone, Copy)]
        enum Block {
            Plain,
            Try { index: usize, in_body: bool },
        }
        let mut plan = Self::default();
        let mut blocks = vec![Block::Plain];
        let mut has_try_table = false;
        for operator in body.get_operators_reader()? {
            match operator? {
                Operator::Block { .. } | Operator::Loop { .. } | Operator::If { .. } => {
                    blocks.push(Block::Plain);
                }
                Operator::TryTable { .. } => {
                    has_try_table = true;
                    blocks.push(Block::Plain);
                }
                Operator::Try { .. } => {
                    blocks.push(Block::Try {
                        index: plan.tries.len(),
                        in_body: true,
                    });
                    plan.tries.push(Try::default());
                }
                operator @ (Operator::Catch { .. } | Operator::CatchAll) => {
                    let Some(Block::Try { index, in_body }) = blocks.last_mut() else {
                        return Err(unsupported("it has a handler outside a try"));
                    };
                    *in_body = false;
                    plan.tries[*index].handlers.push(match operator {
                        Operator::Catch { tag_index } => Some(tag_index),
                        _ => None,
                    });
                }
                Operator::Rethrow { relative_depth } => {
                    match outward(&blocks, relative_depth)?.last() {
                        Some(Block::Try {
                            index,
                            in_body: false,
                        }) => plan.tries[*index].rethrown = true,
                        _ => return Err(unsupported("it rethrows outside a handler")),
                    }
                }
                Operator::Delegate { relative_depth } => {
                    let Some(Block::Try { index: from, .. }) = blocks.pop() else {
                        return Err(unsupported("it delegates outside a try"));
                    };
                    let handler = |blocks: &[Block]| {
                        blocks.iter().rev().find_map(|block| match block {
                            Block::Try {
                                index,
                                in_body: true,
                            } => Some(*index),
                            _ => None,
                        })
                    };
                    let target = handler(outward(&blocks, relative_depth)?);
                    let delegate = match target {
                        target if target == handler(&blocks) => Delegate::Next,
                        Some(index) => {
                            plan.tries[index].is_target = true;
                            Delegate::Try(index)
                        }
                        None => {
                            plan.delegates_to_caller = true;
                            Delegate::Caller
                        }
                    };
                    plan.tries[from].delegate = Some(delegate);
                }
                Operator::End => {
                    blocks.pop();
                }
                _ => {}
            }
        }
        if has_try_table && !plan.tries.is_empty() {
            return Err(unsupported("it mixes two forms of exceptions"));
        }
        Ok(plan)
    }
}

/// The blocks from the outermost up to the one that a depth refers to.
fn outward<T>(blocks: &[T], depth: u32) -> Result<&[T], Error> {
    blocks
        .len()
        .checked_sub(depth as usize)
        .filter(|length| *length > 0)
        .map(|length| &blocks[..length])
        .ok_or_else(|| unsupported("it has a jump to a block that doesn't exist"))
}

struct Converter {
    /// Parameters of each function in the code section.
    parameter_counts: std::vec::IntoIter<u32>,
    /// The values that come with each tag.
    tags: Vec<Vec<ValType>>,
    /// Types to add to the module, for handlers that receive several values.
    new_types: Vec<Vec<ValType>>,
    first_new_type: u32,
}

impl Converter {
    /// Returns `None` if there is nothing to convert.
    fn new(module: &[u8]) -> Result<Option<Self>, Error> {
        let mut types: Vec<Option<FuncType>> = Vec::new();
        let mut tag_types = Vec::new();
        let mut functions = Vec::new();
        let mut plans = Vec::new();
        for payload in Parser::new(0).parse_all(module) {
            match payload? {
                Payload::TypeSection(section) => {
                    for group in section {
                        types.extend(group?.into_types().map(|ty| match ty.composite_type.inner {
                            CompositeInnerType::Func(function) => Some(function),
                            _ => None,
                        }));
                    }
                }
                Payload::ImportSection(section) => {
                    for import in section.into_imports() {
                        if let TypeRef::Tag(tag) = import?.ty {
                            tag_types.push(tag.func_type_idx);
                        }
                    }
                }
                Payload::FunctionSection(section) => {
                    for function in section {
                        functions.push(function?);
                    }
                }
                Payload::TagSection(section) => {
                    for tag in section {
                        tag_types.push(tag?.func_type_idx);
                    }
                }
                Payload::CodeSectionEntry(body) => {
                    let plan = Plan::new(&body)?;
                    if !plan.tries.is_empty() {
                        plans.push(plan);
                    }
                }
                _ => {}
            }
        }
        if plans.is_empty() {
            return Ok(None);
        }

        let parameters = |index: u32| {
            types
                .get(index as usize)
                .and_then(Option::as_ref)
                .map(FuncType::params)
                .ok_or_else(|| unsupported("it refers to a type that doesn't exist"))
        };
        let mut encoder = reencode::RoundtripReencoder;
        let mut converter = Self {
            parameter_counts: functions
                .into_iter()
                .map(|function| Ok(parameters(function)?.len() as u32))
                .collect::<Result<Vec<_>, Error>>()?
                .into_iter(),
            tags: tag_types
                .into_iter()
                .map(|tag| {
                    parameters(tag)?
                        .iter()
                        .map(|value| {
                            encoder
                                .val_type(*value)
                                .map_err(|error| unsupported(&error.to_string()))
                        })
                        .collect()
                })
                .collect::<Result<_, Error>>()?,
            new_types: Vec::new(),
            first_new_type: types.len() as u32,
        };
        for attempt in plans.iter().flat_map(|plan| &plan.tries) {
            for handler in &attempt.handlers {
                let received = converter.received(*handler, attempt.rethrown)?;
                if received.len() > 1 && !converter.new_types.contains(&received) {
                    converter.new_types.push(received);
                }
            }
        }
        Ok(Some(converter))
    }

    /// What a handler finds on the stack.
    fn received(&self, tag: Option<u32>, with_exception: bool) -> Result<Vec<ValType>, Error> {
        let mut values = match tag {
            Some(tag) => self
                .tags
                .get(tag as usize)
                .ok_or_else(|| unsupported("it refers to a tag that doesn't exist"))?
                .clone(),
            None => Vec::new(),
        };
        values.extend(with_exception.then_some(ValType::EXNREF));
        Ok(values)
    }

    /// The type of a block that ends with these values.
    fn block_with(&self, values: &[ValType]) -> BlockType {
        match values {
            [] => BlockType::Empty,
            [value] => BlockType::Result(*value),
            _ => {
                let index = self.new_types.iter().position(|ty| ty == values);
                let index = index.expect("the types of all handlers were collected");
                BlockType::FunctionType(self.first_new_type + index as u32)
            }
        }
    }
}

impl Reencode for Converter {
    type Error = String;

    fn parse_type_section(
        &mut self,
        types: &mut wasm_encoder::TypeSection,
        section: wasmparser::TypeSectionReader<'_>,
    ) -> Result<(), Error> {
        reencode::utils::parse_type_section(self, types, section)?;
        for results in &self.new_types {
            types.ty().function([], results.iter().copied());
        }
        Ok(())
    }

    fn parse_function_body(
        &mut self,
        code: &mut wasm_encoder::CodeSection,
        body: FunctionBody<'_>,
    ) -> Result<(), Error> {
        let parameters = self
            .parameter_counts
            .next()
            .ok_or_else(|| unsupported("it has more code than functions"))?;
        let plan = Plan::new(&body)?;
        if plan.tries.is_empty() {
            code.raw(body.as_bytes());
            return Ok(());
        }

        let mut locals = Vec::new();
        let mut next_local = parameters;
        for group in body.get_locals_reader()? {
            let (count, ty) = group?;
            next_local += count;
            locals.push((count, self.val_type(ty)?));
        }
        // One local for each exception that is thrown again.
        let kept: HashMap<usize, u32> = plan
            .tries
            .iter()
            .enumerate()
            .filter(|(_, attempt)| attempt.rethrown)
            .map(|(index, _)| index)
            .zip(next_local..)
            .collect();
        if !kept.is_empty() {
            locals.push((kept.len() as u32, ValType::EXNREF));
        }

        let mut writer = Writer {
            converter: self,
            plan: &plan,
            kept,
            function: Function::new(locals),
            depth: 1,
            blocks: vec![Block {
                label: 0,
                attempt: None,
            }],
            targets: HashMap::new(),
            caller_target: 0,
            next_try: 0,
        };
        if plan.delegates_to_caller {
            writer.caller_target = writer.open(BlockType::Result(ValType::EXNREF));
        }
        for operator in body.get_operators_reader()? {
            writer.write(operator?)?;
        }
        code.function(&writer.function);
        Ok(())
    }
}

/// A block of the original function.
struct Block {
    /// The block in the converted function that a jump to this one goes to.
    label: u32,
    attempt: Option<OpenTry>,
}

/// A `try` that hasn't ended yet.
struct OpenTry {
    index: usize,
    /// The handler being written, or `None` in the body.
    handler: Option<usize>,
}

/// Writes one converted function. Blocks are numbered from the outside, with
/// the function itself as 0.
struct Writer<'a> {
    converter: &'a mut Converter,
    plan: &'a Plan,
    /// The local that keeps the exception of each `try` that needs it.
    kept: HashMap<usize, u32>,
    function: Function,
    /// How many blocks are open in the converted function.
    depth: u32,
    /// The blocks that are open in the original function.
    blocks: Vec<Block>,
    /// The block to jump to when delegating to a `try`.
    targets: HashMap<usize, u32>,
    caller_target: u32,
    next_try: usize,
}

impl Writer<'_> {
    /// Opens a block and returns its number.
    fn open(&mut self, ty: BlockType) -> u32 {
        self.function.instruction(&Instruction::Block(ty));
        self.depth += 1;
        self.depth - 1
    }

    fn close(&mut self) {
        self.function.instruction(&Instruction::End);
        self.depth -= 1;
    }

    fn jump(&mut self, label: u32) {
        let depth = self.depth - 1 - label;
        self.function.instruction(&Instruction::Br(depth));
    }

    /// The new depth for a jump in the original function.
    fn new_depth(&self, depth: u32) -> Result<u32, Error> {
        let target = outward(&self.blocks, depth)?;
        Ok(self.depth - 1 - target[target.len() - 1].label)
    }

    /// Ends the block that inner blocks delegate to, and throws again what they
    /// pass on.
    fn close_target(&mut self, done: u32) {
        self.jump(done);
        self.close();
        self.function.instruction(&Instruction::ThrowRef);
    }

    fn start_try(&mut self, ty: BlockType) -> Result<(), Error> {
        let index = self.next_try;
        self.next_try += 1;
        let attempt = &self.plan.tries[index];
        let label;
        if attempt.handlers.is_empty() {
            let target = match attempt.delegate {
                None | Some(Delegate::Next) => None,
                Some(Delegate::Try(outer)) => Some(self.targets[&outer]),
                Some(Delegate::Caller) => Some(self.caller_target),
            };
            label = self.depth;
            match target {
                None => {
                    self.open(ty);
                }
                Some(target) => {
                    let catch = Catch::AllRef {
                        label: self.depth - 1 - target,
                    };
                    self.open_try_table(ty, &[catch]);
                }
            }
        } else {
            label = self.open(ty);
            let count = attempt.handlers.len();
            // The first handler goes innermost, so that it comes first.
            for handler in attempt.handlers.iter().rev() {
                let received = self.converter.received(*handler, attempt.rethrown)?;
                self.open(self.converter.block_with(&received));
            }
            let catches: Vec<Catch> = (0..count as u32)
                .zip(&attempt.handlers)
                .map(|(label, handler)| match (*handler, attempt.rethrown) {
                    (Some(tag), false) => Catch::One { tag, label },
                    (Some(tag), true) => Catch::OneRef { tag, label },
                    (None, false) => Catch::All { label },
                    (None, true) => Catch::AllRef { label },
                })
                .collect();
            self.open_try_table(ty, &catches);
        }
        if attempt.is_target {
            let target = self.open(BlockType::Result(ValType::EXNREF));
            self.targets.insert(index, target);
        }
        self.blocks.push(Block {
            label,
            attempt: Some(OpenTry {
                index,
                handler: None,
            }),
        });
        Ok(())
    }

    fn open_try_table(&mut self, ty: BlockType, catches: &[Catch]) {
        self.function
            .instruction(&Instruction::TryTable(ty, Cow::Borrowed(catches)));
        self.depth += 1;
    }

    fn start_handler(&mut self) -> Result<(), Error> {
        let block = self.blocks.last_mut();
        let Some((label, attempt)) =
            block.and_then(|block| Some((block.label, block.attempt.as_mut()?)))
        else {
            return Err(unsupported("it has a handler outside a try"));
        };
        let index = attempt.index;
        let in_body = attempt.handler.is_none();
        attempt.handler = Some(attempt.handler.map_or(0, |handler| handler + 1));
        if in_body {
            if self.plan.tries[index].is_target {
                self.close_target(label);
            }
            self.close();
        }
        self.jump(label);
        self.close();
        if let Some(local) = self.kept.get(&index) {
            self.function.instruction(&Instruction::LocalSet(*local));
        }
        Ok(())
    }

    /// Ends a block, with `end` or `delegate`.
    fn end(&mut self) -> Result<(), Error> {
        let block = self
            .blocks
            .pop()
            .ok_or_else(|| unsupported("it has too many ends"))?;
        let is_target = match block.attempt {
            Some(OpenTry {
                index,
                handler: None,
            }) => self.plan.tries[index].is_target,
            Some(_) => false,
            None => self.blocks.is_empty() && self.plan.delegates_to_caller,
        };
        if is_target {
            self.close_target(block.label);
        }
        self.close();
        Ok(())
    }

    fn write(&mut self, operator: Operator<'_>) -> Result<(), Error> {
        match operator {
            Operator::Try { blockty } => {
                if let wasmparser::BlockType::FuncType(_) = blockty {
                    // It could take values from the stack, which the handlers'
                    // blocks would hide. Compilers don't write this.
                    return Err(unsupported("it has a try with an unusual type"));
                }
                let ty = self.converter.block_type(blockty)?;
                return self.start_try(ty);
            }
            Operator::Catch { .. } | Operator::CatchAll => return self.start_handler(),
            Operator::Delegate { .. } | Operator::End => return self.end(),
            Operator::Rethrow { relative_depth } => {
                let target = outward(&self.blocks, relative_depth)?;
                let local = target[target.len() - 1]
                    .attempt
                    .as_ref()
                    .and_then(|attempt| self.kept.get(&attempt.index))
                    .ok_or_else(|| unsupported("it rethrows outside a handler"))?;
                self.function.instruction(&Instruction::LocalGet(*local));
                self.function.instruction(&Instruction::ThrowRef);
                return Ok(());
            }
            Operator::Br { relative_depth } => {
                let depth = self.new_depth(relative_depth)?;
                self.function.instruction(&Instruction::Br(depth));
                return Ok(());
            }
            Operator::BrIf { relative_depth } => {
                let depth = self.new_depth(relative_depth)?;
                self.function.instruction(&Instruction::BrIf(depth));
                return Ok(());
            }
            Operator::BrTable { targets } => {
                let depths = targets
                    .targets()
                    .map(|depth| self.new_depth(depth?))
                    .collect::<Result<Vec<_>, _>>()?;
                let default = self.new_depth(targets.default())?;
                self.function
                    .instruction(&Instruction::BrTable(depths.into(), default));
                return Ok(());
            }
            Operator::BrOnNull { .. }
            | Operator::BrOnNonNull { .. }
            | Operator::BrOnCast { .. }
            | Operator::BrOnCastFail { .. } => {
                return Err(unsupported("it has an unusual jump next to a try"));
            }
            _ => {}
        }
        if let Operator::Block { .. } | Operator::Loop { .. } | Operator::If { .. } = operator {
            self.blocks.push(Block {
                label: self.depth,
                attempt: None,
            });
            self.depth += 1;
        }
        let instruction = self.converter.instruction(operator)?;
        self.function.instruction(&instruction);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wasmtime::{Engine, Instance, Module, Store};

    /// Converts a module and calls its function `f`, which gets the number of
    /// the exception to throw.
    fn run(source: &str, inputs: &[(i32, Option<i32>)]) {
        let module = wat::parse_str(format!(
            r#"(module
                 (tag $one (param i32))
                 (tag $two (param i32 i64))
                 (tag $other)
                 (func $throw (param $which i32)
                   (if (i32.eq (local.get $which) (i32.const 1))
                     (then (throw $one (i32.const 10))))
                   (if (i32.eq (local.get $which) (i32.const 2))
                     (then (throw $two (i32.const 20) (i64.const 5))))
                   (if (i32.eq (local.get $which) (i32.const 3))
                     (then (throw $other))))
                 {source})"#
        ))
        .unwrap();
        let engine = Engine::default();
        let converted = convert(&module).unwrap();
        let module = Module::from_binary(&engine, &converted).unwrap();
        for (input, expected) in inputs {
            let mut store = Store::new(&engine, ());
            let instance = Instance::new(&mut store, &module, &[]).unwrap();
            let function = instance
                .get_typed_func::<i32, i32>(&mut store, "f")
                .unwrap();
            let result = function.call(&mut store, *input).ok();
            assert_eq!(result, *expected, "with {input}");
        }
    }

    #[test]
    fn handlers_receive_the_values_of_their_tag() {
        run(
            r#"(func (export "f") (param i32) (result i32)
                 try (result i32)
                   local.get 0
                   call $throw
                   i32.const 1
                 catch $one
                   i32.const 1
                   i32.add
                 catch $two
                   i32.wrap_i64
                   i32.add
                 catch_all
                   i32.const 99
                 end)"#,
            &[(0, Some(1)), (1, Some(11)), (2, Some(25)), (3, Some(99))],
        );
    }

    #[test]
    fn jumps_leave_the_right_block() {
        run(
            r#"(func (export "f") (param i32) (result i32)
                 (local $rounds i32)
                 block $out (result i32)
                   loop $again
                     try $t
                       local.get 0
                       call $throw
                       i32.const 7
                       br $out
                     catch $one
                       drop
                       local.get $rounds
                       i32.const 1
                       i32.add
                       local.tee $rounds
                       i32.const 3
                       i32.lt_s
                       br_if $again
                       local.get $rounds
                       br $out
                     catch $other
                       block $a
                         block $b
                           local.get $rounds
                           br_table $b $t $a
                         end
                         i32.const 55
                         return
                       end
                     end
                   end
                   i32.const 66
                 end)"#,
            &[(0, Some(7)), (1, Some(3)), (2, None), (3, Some(55))],
        );
    }

    #[test]
    fn rethrowing_reaches_the_outer_handler() {
        run(
            r#"(func (export "f") (param i32) (result i32)
                 (local $sum i32)
                 try
                   try
                     local.get 0
                     call $throw
                   catch $one
                     local.set $sum
                     try
                       call $other
                     catch $other
                       rethrow 1
                     end
                   catch_all
                     i32.const 1000
                     local.set $sum
                     rethrow 0
                   end
                 catch $one
                   local.get $sum
                   i32.add
                   local.set $sum
                 catch_all
                   local.get $sum
                   i32.const 1
                   i32.add
                   local.set $sum
                 end
                 local.get $sum)
               (func $other (throw $other))"#,
            &[
                (0, Some(0)),
                (1, Some(20)),
                (2, Some(1001)),
                (3, Some(1001)),
            ],
        );
    }

    #[test]
    fn delegating_skips_the_handlers_between() {
        run(
            r#"(func (export "f") (param i32) (result i32)
                 try $outer (result i32)
                   try (result i32)
                     block (result i32)
                       try (result i32)
                         local.get 0
                         call $throw
                         i32.const 1
                       delegate $outer
                     end
                   catch_all
                     i32.const -1
                   end
                 catch $one
                 end)"#,
            &[(0, Some(1)), (1, Some(10)), (2, None), (3, None)],
        );
    }

    #[test]
    fn delegating_to_the_next_handler_changes_nothing() {
        run(
            r#"(func (export "f") (param i32) (result i32)
                 try $outer (result i32)
                   try (result i32)
                     local.get 0
                     call $throw
                     i32.const 1
                   delegate $outer
                 catch_all
                   i32.const 5
                 end)"#,
            &[(0, Some(1)), (1, Some(5)), (3, Some(5))],
        );
    }

    #[test]
    fn delegating_to_the_caller_skips_every_handler() {
        run(
            r#"(func $inner (param i32) (result i32)
                 try (result i32)
                   try (result i32)
                     local.get 0
                     call $throw
                     i32.const 1
                   delegate 1
                 catch_all
                   i32.const -1
                 end)
               (func (export "f") (param i32) (result i32)
                 try (result i32)
                   local.get 0
                   call $inner
                 catch_all
                   i32.const 8
                 end)"#,
            &[(0, Some(1)), (1, Some(8)), (3, Some(8))],
        );
    }

    #[test]
    fn delegating_from_a_handler_uses_the_outer_try() {
        // The inner try is in its handler, so it can't catch this itself.
        run(
            r#"(func (export "f") (param i32) (result i32)
                 try (result i32)
                   try $middle (result i32)
                     i32.const 3
                     call $throw
                     i32.const 1
                   catch_all
                     try (result i32)
                       local.get 0
                       call $throw
                       i32.const 2
                     delegate $middle
                   end
                 catch $one
                 end)"#,
            &[(0, Some(2)), (1, Some(10)), (2, None)],
        );
    }

    #[test]
    fn other_modules_stay_as_they_are() {
        let module = wat::parse_str(
            "(module (tag $t) (func (block $b (try_table (catch $t $b) (throw $t)))))",
        )
        .unwrap();
        assert!(matches!(convert(&module), Ok(Cow::Borrowed(_))));
    }
}
