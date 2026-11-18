# Fenced code

Settings in TOML:

```toml
name = "orbit"
[deps]
serde = "1"
```

Kotlin:

```kotlin
fun main() = println("hi")
```

Haskell:

```haskell
main = putStrLn "hi"
```

```ocaml
let () = print_endline "hi"
```

```nix
{ pkgs }: pkgs.hello
```

```fish
set -x PATH $PATH ~/bin
```

```proto
message Point { int32 x = 1; }
```

```scheme
(define (twice x) (* 2 x))
```

```commonlisp
(defun twice (x) (* 2 x))
```

```graphql
query { points { x } }
```

```vue
<template><p>{{ msg }}</p></template>
```

```svelte
<p>{count}</p>
```
