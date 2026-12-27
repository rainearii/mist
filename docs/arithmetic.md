# Optional arithmetic module

Load [arithmetic.xml](../examples/arithmetic.xml) with
`--module examples/arithmetic.xml` from the repository root. The module
defines the global Lua function `doMath`. Skip this module if your profile
already supplies that function.

```lua
local result, reason = doMath("2 * (3 + .5)")
assert(result, reason)  -- 7
doMath("2^3^2", true)   -- echoes 512 and returns the number
```

The first argument is a string. Digits and a decimal point form a number.
Whitespace may separate tokens. Use parentheses to group terms. Powers
(`^`) associate to the right and bind more tightly than unary `+` or `-`,
so `-2^2` gives −4 and `2^-2` gives 0.25. Multiplication and division
precede addition and subtraction. Operators within each of those two
groups run left to right. Calculations use floating-point arithmetic.

A successful call returns a number. A truthy second argument also echoes
the result with a newline. Invalid input, division by zero and non-finite
results return `nil` and a message without echoing. Input is limited to
512 bytes and 32 nested parsing steps, including signs, parentheses and
right operands. The parser accepts no variables, calls, scientific
notation or Lua code. It uses no LPeg or dynamic evaluation.

## Origin

This independent example implements the operations described by hempa's
*Math Expression Evaluator* (`simple-arithmetic-function` version 1)
in the [pinned catalogue](../tools/catalogue.json). The listed archive
contains a nested 7z with only `lpeg.dll` and lacks the Lua implementation.
The argument conventions and error behavior above are local choices.
The [original archive's results](catalogue-results.md) remain separate
from the example tests, which run with
`cargo test -p mud-client --test arithmetic`.
