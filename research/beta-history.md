# Replaying PHP fixes on beta.2

## Selection and scoring

We selected eight changes by reading upstream commits before running
[Briarpatch beta.2](https://github.com/kghamilton89/briarpatch/releases/tag/v0.9.0-beta.2).
The first five changes remove six private methods identified as unused
by their maintainers. The last three correct five broken calls on
`$this`. Each project link opens the fix. Method links show the original
source. The last column points to a separate private method's caller.

| Change | Class | Original declaration or broken call | Known call |
| --- | --- | --- | --- |
| [OpenMage](https://github.com/OpenMage/magento-lts/commit/0df7e647b474fdf3c3e4e60d5d32446c3ddee1d5) | `Varien_File_Uploader` | [`_getMimeType` L492](https://github.com/OpenMage/magento-lts/blob/794820dc60493572aca2b9680e1f56010aaea1b3/lib/Varien/File/Uploader.php#L492) | [`_setUploadFileId`](https://github.com/OpenMage/magento-lts/blob/794820dc60493572aca2b9680e1f56010aaea1b3/lib/Varien/File/Uploader.php#L151) |
| [Sylius](https://github.com/Sylius/Sylius/commit/3c4aaa8821cffb499c13d80c4bba944570bcb1f5) | `Sylius\Bundle\CoreBundle\Controller\OrderController` | [`getOrderManager` L236](https://github.com/Sylius/Sylius/blob/6f4f0b722cb7f512a80131d26da919ab971bb6bc/src/Sylius/Bundle/CoreBundle/Controller/OrderController.php#L236), [`getPayum` L244](https://github.com/Sylius/Sylius/blob/6f4f0b722cb7f512a80131d26da919ab971bb6bc/src/Sylius/Bundle/CoreBundle/Controller/OrderController.php#L244) | — |
| [Wikibase](https://github.com/wikimedia/mediawiki-extensions-Wikibase/commit/56c39d639861f6bb1ca2db353470f12873b0dbf1) | `Wikibase\Repo\Api\SearchEntities` | [`getEntityIdsForTermSearchResults` L104](https://github.com/wikimedia/mediawiki-extensions-Wikibase/blob/871450fcd885c76e4a03dc8a2fa417f0edce9170/repo/includes/Api/SearchEntities.php#L104) | [`getSearchEntries`](https://github.com/wikimedia/mediawiki-extensions-Wikibase/blob/871450fcd885c76e4a03dc8a2fa417f0edce9170/repo/includes/Api/SearchEntities.php#L217) |
| [Doctrine](https://github.com/doctrine/orm/commit/1d3fe87215df01eb6828fdcc8a4cdc03d6b7a137) | `Doctrine\ORM\Tools\SchemaValidator` | [`columnExistsOnEntity` L262](https://github.com/doctrine/orm/blob/5a6c398ea02629829450e89afef0e40fe3d765a7/lib/Doctrine/ORM/Tools/SchemaValidator.php#L262) | — |
| [Shopware](https://github.com/shopware5/shopware/commit/811e8b86f946fc6ea35eac9d5563e3c4a525f4e8) | `sOrder` | [`isArticleOutOfStock` L953](https://github.com/shopware5/shopware/blob/28cf5246e3f99408ef30cb95c04e5e6a0d78b6a0/engine/Shopware/Core/sOrder.php#L953) | [`getVariantEsd`](https://github.com/shopware5/shopware/blob/28cf5246e3f99408ef30cb95c04e5e6a0d78b6a0/engine/Shopware/Core/sOrder.php#L250) |
| [Dolibarr](https://github.com/Dolibarr/dolibarr/commit/d270efcc6fc4904c59aac3fe15da6ec32621b47c) | `FormSetup` | [`setErrors` L251](https://github.com/Dolibarr/dolibarr/blob/03f4f9d5308816ab83db279fe5473ab54f60f672/htdocs/core/class/html.formsetup.class.php#L251) | — |
| [Moodle](https://github.com/moodle/moodle/commit/5ca85a1efe7fcab9c989567169506ee4829c2e89) | `file_storage` | [`move_to_trash` L1329](https://github.com/moodle/moodle/blob/23ab0d7788d5955d906abea50485ed5bb6c0ba11/lib/filestorage/file_storage.php#L1329), [`move_to_trash` L1448](https://github.com/moodle/moodle/blob/23ab0d7788d5955d906abea50485ed5bb6c0ba11/lib/filestorage/file_storage.php#L1448), [`move_to_trash` L1607](https://github.com/moodle/moodle/blob/23ab0d7788d5955d906abea50485ed5bb6c0ba11/lib/filestorage/file_storage.php#L1607) | [`get_or_create_referencefileid`](https://github.com/moodle/moodle/blob/23ab0d7788d5955d906abea50485ed5bb6c0ba11/lib/filestorage/file_storage.php#L1154) |
| [TYPO3](https://github.com/TYPO3/typo3/commit/4dbd0734f654bf51b30bc22fccc6709087fadcbe) | `Tx_Extbase_Persistence_Mapper_DataMap` | [`getColumnsDefinition` L278](https://github.com/TYPO3/typo3/blob/0b96970680917f52dfb2c55ec0433bc158ca811f/typo3/sysext/extbase/Classes/Persistence/Mapper/DataMap.php#L278) | — |

Run `briarpatch review .` before and after each change using the
[pinned source selections](calibration/beta-history.txt). Count a hit
only if the warning identifies the original file, line, class and method
and clears after the fix. Count each call site separately. Check that the
four methods with known callers stay off the list in both revisions.
Report incomplete scans separately and never treat them as clean.
