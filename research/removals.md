# Replaying private method removals across six PHP projects

Briarpatch flagged **16 of 16 private methods** that maintainers later
removed as unused. All 21 nearby methods with known callers had an entry
path both before and after the changes. The only candidates that left the
review lists were the 16 removals. A follow-up review found **five false
alarms** among the 11 candidates that stayed on the lists.

## What we tested

We chose seven changes from six projects outside the
[earlier study](private-history.md). We committed the
[revisions and input hashes](calibration/removals.txt) and
[37 labels](calibration/removal_labels.csv) before scoring. The analyser
stayed at `80e7ddc` throughout.

Each link opens the upstream change. File counts cover the selected PHP
source in **each** revision. The last column counts all private method
candidates in that selection, including those outside the labelled set.

| Change | Source | Files | Removals flagged | Called controls | Candidates before → after |
| --- | --- | ---: | ---: | ---: | ---: |
| [CodeIgniter request](https://github.com/codeigniter4/CodeIgniter4/commit/a4ba66d4f329f4b6965ce49e8a52d408dd7d80fc) | `system` | 495 | 1/1 | 1 | 1 → 0 |
| [CodeIgniter autoloader](https://github.com/codeigniter4/CodeIgniter4/commit/7ad5d96ca87536823c06e2636bf223970bd17546) | `system` | 499 | 1/1 | 2 | 1 → 0 |
| [Shopware navigation](https://github.com/shopware/shopware/commit/9bd942342c2d3a8a2fa6164de92505f71f7ee2ff) | `src` | 2,970 | 7/7 | 3 | 10 → 3 |
| [wallabag commands](https://github.com/wallabag/wallabag/commit/a19e212f433be7d989f27c6271cba9a84fcefac9) | `src` | 146 | 3/3 | 7 | 3 → 0 |
| [WooCommerce products](https://github.com/woocommerce/woocommerce/commit/76be1df957374bb931a97a0bd0d3059f1872e5ad) | `plugins/woocommerce/includes` | 620 | 1/1 | 0 | 7 → 6 |
| [Craft CMS](https://github.com/craftcms/cms/commit/4a2d591d3843678695735537605821e5fff1f778) | `src` | 867 | 2/2 | 2 | 2 → 0 |
| [PrestaShop translations](https://github.com/PrestaShop/PrestaShop/commit/1e070c0f6d75d3c2a021ea6fab4148b7b4373d31) | `src` | 2,038 | 1/1 | 6 | 3 → 2 |

Briarpatch found no references to 13 of the removed methods. The other
three had callers, but those callers were themselves unreachable from
any entry point the analyser could see. Two examples show why that
distinction matters.

- In Shopware, `loadChildren` was the only caller of `getMissingIds`.
  Both appeared on the list. Another helper, `loadCategories`, also had
  [a call from the public method `loadLevel`](https://github.com/shopware/shopware/blob/acc1693ec399baf5790526da897af94601aa26fd/src/Core/Content/Category/Service/NavigationLoader.php#L94)
  and stayed off the list.
- In wallabag, four command classes declared `getDoctrine`. Briarpatch
  flagged the three copies removed upstream and preserved the one with
  [a caller in `TagAllCommand`](https://github.com/wallabag/wallabag/blob/f39152ad6e62f1ea43f501e88a8839526d77ef6c/src/Wallabag/CoreBundle/Command/TagAllCommand.php#L44).

## Five false alarms in included templates

After scoring, we found callers for **five of the 11 remaining candidates**
in both WooCommerce revisions. These cases sit outside the original
21 controls. All five were reported as `no_reference_found`.

- [The status report](https://github.com/woocommerce/woocommerce/blob/76be1df957374bb931a97a0bd0d3059f1872e5ad/plugins/woocommerce/includes/admin/class-wc-admin-status.php#L35-L41) uses
  `include_once`. Its template calls [`output_tables_info`](https://github.com/woocommerce/woocommerce/blob/76be1df957374bb931a97a0bd0d3059f1872e5ad/plugins/woocommerce/includes/admin/views/html-admin-page-status-report.php#L466)
  and [`output_plugins_info`](https://github.com/woocommerce/woocommerce/blob/76be1df957374bb931a97a0bd0d3059f1872e5ad/plugins/woocommerce/includes/admin/views/html-admin-page-status-report.php#L622-L632).
- [The product panel](https://github.com/woocommerce/woocommerce/blob/76be1df957374bb931a97a0bd0d3059f1872e5ad/plugins/woocommerce/includes/admin/meta-boxes/class-wc-meta-box-product-data.php#L28-L37)
  uses `include`. Its [template](https://github.com/woocommerce/woocommerce/blob/76be1df957374bb931a97a0bd0d3059f1872e5ad/plugins/woocommerce/includes/admin/meta-boxes/views/html-product-data-panel.php#L28-L52)
  calls `get_product_type_options`, `get_product_data_tabs` and `output_tabs`.

A two-file example reproduces the problem with either form of inclusion.
Save these files together and run `briarpatch parse . --symbols` there.

```php
<?php // Panel.php
class Panel {
    public static function render() { include __DIR__ . '/view.php'; }
    private static function tabs() {}
}
```

```php
<?php // view.php
self::tabs();
```

At `80e7ddc`, both files parsed but `tabs` had `no_reference_found`.
Moving the call directly into `render` produced `entry_path`.

### Follow-up after tracing template calls

[Private review](../docs/symbols.md#private-method-review) now follows
`self::tabs()` back to `render`. Removing the call restores
`no_reference_found`. Replaying the same 14 snapshots changed only the
five WooCommerce methods above, each from `no_reference_found` to
`entry_path` in both revisions. The WooCommerce candidate counts fell
from 7 → 6 to **2 → 1**. The one method removed upstream still appeared
before its removal. All 16 removal labels and 21 controls kept their
original results.

To compare with the historical run below, build the current checkout
with `cargo build --locked --release` and rerun
`python3.12 -B research/calibration/removals.py "$study"` in the same shell.

## Reviewing the six remaining candidates

We searched the full after-revision archives for each method name, checked
the callers against the declaring class and compared upstream history.
We found no further false alarms. These are retrospective observations,
separate from the original 37 labels.

| Candidate | Evidence |
| --- | --- |
| Shopware [`convertToOperationId` and `convertToHumanReadable`](https://github.com/shopware/shopware/blob/9bd942342c2d3a8a2fa6164de92505f71f7ee2ff/src/Core/Framework/Api/ApiDefinition/Generator/OpenApi/OpenApiDefinitionSchemaBuilder.php#L496-L509) | The first calls the second. Neither has a caller outside the pair. The path builder uses its own copies. A [later change](https://github.com/shopware/shopware/commit/d9bb5e27280447c9b48178d46f20e4dcece995bd) removed just these two methods from the schema builder. |
| Shopware [`ShopService::setSystemConfig`](https://github.com/shopware/shopware/blob/9bd942342c2d3a8a2fa6164de92505f71f7ee2ff/src/Recovery/Install/src/Service/ShopService.php#L356-L386) | The installer calls the injected configuration service directly. A [larger installer rewrite](https://github.com/shopware/shopware/commit/5b7cda0bd7da770a4b38dfa81fd54eb071462637) removed the helper. This is the weakest evidence because the rewrite also removed active code. |
| PrestaShop `getFormattedLanguageCode` | [Changing the importer](https://github.com/PrestaShop/PrestaShop/commit/fa92cfe10dc83a811dc5fa82fd5634b41681e915) removed its caller. The method went from `entry_path` to `no_reference_found` across that change. |
| PrestaShop [`generateHtaccessOnMultiViews`](https://github.com/PrestaShop/PrestaShop/blob/1e070c0f6d75d3c2a021ea6fab4148b7b4373d31/src/Adapter/Tools.php#L127-L168) | Both public wrappers call the legacy API directly. PrestaShop [removed both private helpers](https://github.com/PrestaShop/PrestaShop/commit/d0f9edeb15b7c1b249d8b7fdb692987d3270f6f2) in a later cleanup. |
| WooCommerce `filter_non_variation_attributes` | [The original callback](https://github.com/woocommerce/woocommerce/blob/2992e22507cf5785decf0b51d29a14d43c719dd6/plugins/woocommerce/includes/admin/meta-boxes/class-wc-meta-box-product-data.php#L190-L191) disappeared in [a change to the variations panel](https://github.com/woocommerce/woocommerce/commit/ab770510c16cef13dda57e63ba761ff2a772b42c). The [declaration remained](https://github.com/woocommerce/woocommerce/blob/76be1df957374bb931a97a0bd0d3059f1872e5ad/plugins/woocommerce/includes/admin/meta-boxes/class-wc-meta-box-product-data.php#L167-L178). |

### Replaying the WooCommerce callback

At `00db98c`, Briarpatch treated both `array(__CLASS__, 'method')` callbacks
as possible names. With [class-aware callback lookup](../docs/symbols.md#string-and-array-callbacks),
both filters have an entry path in the parent revision. After the change,
only `filter_variation_attributes` retains one. Its sibling has
`no_reference_found`. The two scans each covered 623 PHP files.

To repeat this check, run `briarpatch parse plugins/woocommerce/includes --symbols`
at each linked revision and inspect `WC_Meta_Box_Product_Data`. The original
14 snapshots retained the same private candidate lists. Four private methods
in each WooCommerce snapshot moved from uncertain to `entry_path`.

## Limits

We deliberately selected known removals. Seven came from one Shopware
change. The 21 controls cover visible callers. A later deletion alone
cannot establish that a method was unused. This sample cannot estimate
the false-positive rate on a new project. Keep findings advisory,
especially where [reflection can hide calls](private-methods.md#enforcement-decision).

## Reproduce

Run from the repository root with Git history containing the pinned
commit, the project Rust toolchain and Python 3.12 on macOS or Linux.
Download the archives once. The [scorer](calibration/removals.py) then
works offline without executing any PHP.

```sh
set -eu
mkdir -p target
study=$(mktemp -d target/replay.XXXXXX)
mkdir "$study/source"
git archive 80e7ddc57ee982f3a9721da84d9bc515668168eb | tar -x -C "$study/source"
cargo build --locked --release --manifest-path "$study/source/Cargo.toml" --target-dir "$study/build"
while read -r sample stage repo root revision digest; do
  curl -fsSL --retry 2 "https://codeload.github.com/$repo/tar.gz/$revision" \
    -o "$study/$revision.tar.gz"
done < research/calibration/removals.txt
python3.12 -B research/calibration/removals.py "$study" --binary "$study/build/release/briarpatch"
```

The [source selection](calibration/validation.py) skips tests, fixtures
and dependencies. Each hash covers the selected PHP files, the generated
configuration and the root `composer.json` when present. A dash in
`after_line` marks a removal. Its first line number points to the
declaration. Other rows point to a caller in each revision. The scorer
rejects incomplete scans and checks that each removed method disappears
while its class remains. It compares candidates by file, class and method
so line shifts alone do not count as changes.
