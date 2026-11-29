Language packs bundled with Deskwerk Docs
=========================================

These are craft-i18n's published Language pack archives (release language-packs-2), unmodified,
each from https://github.com/storytold/craft-i18n/releases/download/language-packs-2/<locale>.tar.zst
and checked against the size and SHA-256 in Deskwerk Docs' packaging/language-packs.tsv.

Deskwerk Docs reads them as data at runtime: at start-up it unpacks each into its Language packs
folder, where it can be removed in File > Options > Language. They are not part of the program.

Each archive holds pack.toml (the upstream source, version and licence of every file) and the
upstream licence texts in LICENCES/:

  de, de-ch  German spelling: de_DE_frami / de_CH_frami (igerman98 by Bjoern Jacke, frami
             additions by Franz Michael Baumann), GPL-2.0-only OR GPL-3.0-only. Source:
             https://www.j3e.de/ispell/igerman98/ and
             https://github.com/LibreOffice/dictionaries/tree/4f1df64b2e8e14751aa7c2205d170ca016071315/de
             German hyphenation patterns (hyph-utf8): MIT
  fr         French spelling: Dictionnaires orthographiques français 7.7 (Grammalecte, Olivier R.),
             MPL-2.0. Source: https://grammalecte.net/ and
             https://github.com/LibreOffice/dictionaries/tree/4f1df64b2e8e14751aa7c2205d170ca016071315/fr_FR/dictionaries
             French hyphenation patterns (hyph-utf8, hyph-fr): MIT

The GPL licence of the German dictionary covers the dictionary only: Deskwerk Docs (MIT OR
Apache-2.0) is a separate program that reads it as a file, as it reads a system dictionary.
