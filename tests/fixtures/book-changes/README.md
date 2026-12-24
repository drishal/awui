# The shared change-log fixture

`book-changes.json` is a `book-changes.json` file in the state folder, written by
one server and read by the other. Its keys are camelCase (`prevText`, `postHash`,
`root`), the contract both `src/server/book/store.ts` and
`crates/awui-core/src/book/store.rs` use. Its `postHash` matches
`tests/fixtures/book/user/preferences.md` and its `prevText` is an earlier state
of that chapter. Tests copy the file into a temp state folder, replace `root`
and `memory.dir` with that test's temp book path (the realpath), and undo the
change with either server; the other server's edit is then visible to it. `root`
is stored only and never reaches a response: the API change view has no `root`
field.
