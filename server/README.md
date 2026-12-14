# Play together server

One Cloudflare Worker with a Durable Object per group. Free plan.

This needs Node 20 and Wrangler 4.40. Newer Wrangler releases need Node 22, so the version
is given in every command.

## Try it on this PC (no account)

```
cd server
npx wrangler@4.40 dev
```

Set `SERVER` in `version-2/crates/together/src/lib.rs` to `ws://127.0.0.1:8787` and build the app.

## Connect it for real

```
cd server
npx wrangler@4.40 login
npx wrangler@4.40 deploy
```

`deploy` prints an address like `https://launched-together.<your-subdomain>.workers.dev`.
Put it in `version-2/crates/together/src/lib.rs`, with `wss://` in place of `https://`:

```rust
pub const SERVER: &str = "wss://launched-together.<your-subdomain>.workers.dev";
```

Build and release the app. Nothing else changes: the Play together button appears once
`SERVER` is not empty.

## Tests

With `dev` running:

```
cd version-2/crates/together
TOGETHER_SERVER=ws://127.0.0.1:8787 cargo test --test room -- --ignored
```

In PowerShell, set `$env:TOGETHER_SERVER = 'ws://127.0.0.1:8787'` first, then run the
`cargo test` line without the prefix.
