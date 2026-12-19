## Acknowledgment

Hello. We have received your request and understand it as follows.

**Request**: In C++ code, `csp neighbors` and `impact` often cannot tell which method a call
reaches. This happens in two common cases. The first is an object declared with constructor
arguments inside a function, such as `Log sink(Mode::kStrict);`. The second is a class declared in
a `.h` header. In both cases csp falls back to every method with that name.

**Current status**: Confirmed on our benchmark code. 134 C++ calls lost their single, sure target
after a recent change made each function's local variables visible only inside that function.

**Impact and severity**: Low. Search results are not affected. Only the call links that
`neighbors` and `impact` report for C++ are less precise than they could be.

**Next steps**: We will teach csp to read both cases. Calls on such objects and on header classes
will then link to the right method, and search results will stay the same. We will follow up when
the change is ready for review.

Please let us know if anything above does not match what you need. Thank you.

## Resolution

Hello. The change you requested is ready for review.

**What was wrong**: For C++ code, `csp neighbors` and `impact` could not tell which method a call
reaches in two common cases. The first is an object declared with constructor arguments inside a
function, such as `Log sink(Mode::kStrict);`. The second is a class declared in a `.h` header. In
both cases csp fell back to every method with that name. A call to a method declared in a header
and defined in a `.cpp` file was also split between the two.

**What we changed**: csp now reads `T x(args);` inside a function as an object of type `T`. It reads
a `.h` header as C++ when the header clearly contains C++ code, and reads plain C headers exactly as
before. A call now links to the method's definition rather than to its bare declaration. On our
63-repository benchmark, the share of C++ calls without a single, sure target fell from about 67%
to about 57%. Search results did not change.

**How to check**: After you update csp, `csp neighbors` and `csp impact` on such a C++ call show the
one method it reaches instead of every method with that name. Cached indexes rebuild automatically
on first use. Rebuild an index you saved with `--index` by running `csp index` again.

**Release status**: PR #300 is in review. The change ships in a release after it is merged.

Please let us know if you find anything else. Thank you.
