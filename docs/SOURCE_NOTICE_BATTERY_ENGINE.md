# Battery engine source notice and permission record

The embedded charging engine is derived from the QSC-Battery source archive
`QSC-Battery-main.zip` supplied for this integration. The original source
identifies contributors as `top大佬` and `许小墨`; those names are retained for
attribution. The upstream project is `https://github.com/Eikeitsu/QSC-Battery`.

The HanniBomb maintainer has explicitly confirmed that permission was obtained
from the original QSC-Battery maintainer/rightsholder to integrate this charging
implementation into HanniBomb. This notice records that confirmation; it does
not invent or expand the terms of the permission that was granted.

The QSC-derived charging engine is bundled inside HanniBomb at
`module/battery_engine/`. It is not installed as a second Magisk, KernelSU, or
APatch module. Its service is started and supervised by HanniBomb's existing
`module/service.sh`, and its settings are stored under HanniBomb's own persistent
configuration and data directories. QSC-specific self-update and optional device
reporting paths are disabled; HanniBomb owns updates and module lifecycle.

The original QSC attribution is preserved for the embedded charging engine.
