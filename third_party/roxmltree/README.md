# roxmltree 0.21.3

Source from the [upstream crate](https://crates.io/crates/roxmltree/0.21.3) under MIT or Apache-2.0. The archive SHA-256 is `4a9cd7b33b8883867a277a43930e18c9ba8a6e0c4950fddc95e4bab50609787a`. The two upstream licenses and tokenizer tests are included.

The public parser cannot build a tree from serializer offsets. The local extension in `src/parse/generated.rs` binds generated SBML to the finished UTF-8 buffer without scanning the tags again. It uses the same tree construction, attribute normalization, namespace handling and node limits as the standard parser. Raw XML fragments always use the tokenizer. Package markup and extensions use the full parser.

When updating, copy the new crate's source, original manifest without the benchmark workspace, and licenses. Keep the shared tree construction function in `src/parse.rs`, the crate-visible character check in `src/tokenizer.rs`, and the generated document module. Compare ordinary and indexed trees with the document tests in `crates/sbmlutils`. Run the tokenizer tests and the specification conformance suite as well.
