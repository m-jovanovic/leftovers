# Contributing

Thanks for helping. Bug reports, ideas and pull requests are all welcome.

## Reporting a problem

[Open an issue](https://github.com/m-jovanovic/leftovers/issues/new/choose). A wrong "probably done" matters most, because it can cost someone their work. Check the [known limits](../README.md#known-limits) first.

For a security problem, follow [SECURITY.md](SECURITY.md) instead.

## Changing the code

1. For anything bigger than a small fix, open an issue first, so that we agree on it before you spend the time.
2. Set up your system as described under [Build it from source](../README.md#build-it-from-source).
3. Read [AGENTS.md](../AGENTS.md). It has the layout, the status rules and the rules that never bend. It is written for people and coding agents alike.
4. Run the checks:

   ```sh
   cargo fmt --all --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   ```

5. Open a pull request with small commits that each build.

You do not need any leftovers of your own to work on the window. `cargo run -p leftovers-app -- --sample` opens it with made-up data, and cleaning up there runs nothing real. Handing off does open the agent you pick.

By contributing, you agree that your work is under the [MIT licence](../LICENSE).
