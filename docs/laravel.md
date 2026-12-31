# Laravel support

Run `briarpatch parse . --symbols` at the application root. In the JSON,
look up a file in `file_reachability` and follow each `from` back to a
starting file. The `via` field explains each step. For example, an Artisan
command with no direct callers can still have a path through its console
kernel.

The scan must be complete and the root `composer.json` must require
`laravel/framework`. Command and policy discovery also need a single
production PSR-4 namespace mapped to `app/`. Briarpatch recognises the
code patterns below without booting Laravel. A path shows how a file
could be loaded. **A missing path cannot prove that code is unused.**
These diagnostics do not affect `briarpatch check`.

## Verified applications

Each row links to the source we scanned. Versions come from
`composer.lock`. The table counts files reached without extra configuration
out of the files identified independently in each sample. Repeated releases
of an application can contain the same files.

| Laravel | Application | PHP files parsed | Controller files | Artisan commands | Policies |
| --- | --- | ---: | ---: | ---: | --- |
| 10.50.0 | [LinkAce 2.4.3](https://github.com/Kovah/LinkAce/tree/38261c185dfc10096886de9630e15d2ab5495f05) | 709 | 46/46 | 9/9 | 9/9 explicit |
| 11.57.1 | [LinkAce 2.6.5](https://github.com/Kovah/LinkAce/tree/4c83ef03cc8d4bdf52eba010765cfdaeb2f461a3) | 799 | 47/47 | 12/12 | 9/9 explicit |
| 12.60.2 | [BookStack 26.03.5](https://github.com/BookStackApp/BookStack/tree/cfeb035548fb944d68902d10fb7038ca744fcdcc) | 1,438 | 70/70 | 16/16 | No sample |
| 13.40.0 | [Koel 10.0.0](https://github.com/koel/koel/tree/1cd9caa89911ddf6d781d5bed38111158c590b45) | 1,763 | 51/51 Subsonic | 32/32 | 13/13 inferred |
| 13.47.0 | [BookStack e319860](https://github.com/BookStackApp/BookStack/tree/e3198608d9f6c797ab31fec8b3fa38821ed45f33) | 1,537 | 75/75 | 17/17 | No sample |
| 13.49.0 | [LinkAce 2.7.0](https://github.com/Kovah/LinkAce/tree/387ff507ee7910720fba995caf349f1bfe9d3c3d) | 802 | 47/47 | 12/12 | 9/9 explicit |

Controller counts cover local registrations matched in the web and API
route files of BookStack and LinkAce. Koel's count covers only its
Subsonic endpoint map. A controller can serve many routes. For example,
[one BookStack route](https://github.com/BookStackApp/BookStack/blob/cfeb035548fb944d68902d10fb7038ca744fcdcc/routes/web.php#L173)
names `ajaxDestroy`. The file is reachable, but the
[controller action](symbols.md#laravel-controller-actions) has status
`unresolved_relation`. The scan could not follow every parent or trait
needed to finish looking up that method. Running `briarpatch review .`
points to the registration on line 173 and asks you to verify the method.
The newer BookStack snapshot no longer registers that route.

## What the trace follows

| Convention | Verified examples | Limits |
| --- | --- | --- |
| [Provider files](symbols.md#laravel-provider-files) | LinkAce's `config/app.php`, BookStack's custom `app/Config/app.php` and Koel's `bootstrap/providers.php` | Package discovery, cached configuration and runtime path changes are outside the trace. |
| [Routes](symbols.md#laravel-route-discovery) | BookStack's literal includes, LinkAce's route groups and Koel's custom routing callback with separate console and channel files | Computed paths and arbitrary route loaders need explicit entry points. |
| [Artisan commands](symbols.md#laravel-console-commands) | BookStack and LinkAce load a directory in the kernel. Koel uses the default command directory and includes four commands with a local abstract base. | Custom bindings and computed command directories can hide registrations. |
| [Authorization policies](symbols.md#laravel-authorization-policies) | LinkAce names policies explicitly. Koel pairs models and policies by name. | Nested model directories and custom runtime resolution are outside name inference. |

## When a route file is missing

Koel [builds two route paths at runtime](https://github.com/koel/koel/blob/1cd9caa89911ddf6d781d5bed38111158c590b45/app/Providers/RouteServiceProvider.php#L12-L20).
To include those files, add their exact paths at the top of
`briarpatch.toml` and repeat the scan.

```toml
entry_points = ["routes/web.base.php", "routes/api.base.php"]
```

Both files should now have `configured` in their entry point reasons.
Use the [paths from your own application](symbols.md#configured-entry-points).
See the [reproduction steps](../research/file-paths.md#laravel-support-matrix)
to verify the table offline after downloading the snapshots.
