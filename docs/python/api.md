---
# Show the methods of `LosslessFloat` (h4) in the docs site's on-page table of contents.
tableOfContents:
  minHeadingLevel: 2
  maxHeadingLevel: 4
---

# Python API

Everything the `jiter` package exports.
The guides are [parsing JSON](parsing.md), [partial JSON](partial.md),
[floats](floats.md), [the string cache](string-cache.md) and [writing JSON](serializing.md).

`jiter.__version__` is the version of the package, as a `str`.

::: jiter
    options:
        members:
            - from_json
            - loads
            - to_json
            - dumps
            - LosslessFloat
            - cache_clear
            - cache_usage
