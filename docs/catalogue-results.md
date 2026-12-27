# Community package results

Tested on 21 December 2026 using an optimized Linux x86-64 build from
the build 115 source (`f70bd49`). All five offline VM stages
passed the [pinned checks](../tools/catalogue.json). See the
[test procedure and limitations](catalogue.md) for the scope of these checks.
Startup success leaves game-specific behavior and native Windows rendering unverified.

| Source | Items | Clean inspection | Package startup | Module startup | All three |
| --- | ---: | ---: | ---: | ---: | ---: |
| Public catalogue | 258 | 257 | 242 | 243 | 242 |
| Wiki supplement | 5 | 5 | 5 | 5 | 5 |
| Total | 263 | 262 | 247 | 248 | 247 |

The standalone totals include `mudlet-mapper.xml` in both modes following
the XML package change in `c63c046`. The 34 [behavior checks](catalogue.md#package-specific-checks)
passed in both modes. Twenty-two exercised standalone add-ons and twelve
used companion modules, a map or saved profile data. That gives **259 of
263 original downloads** with a verified startup configuration in both modes.

Three [corrected copies](catalogue.md#optional-corrected-copies) passed
separate tests in both modes. CK completed shutdown, ProgressDisplayinator
displayed rates at zero and sixty seconds, and PRS initialized chat and
changed zoom with a map loaded. Including those modifications gives
**262 of 263** with a tested path in both modes.

The remaining arithmetic archive contains only a nested Windows DLL and
metadata. The [independent arithmetic module](arithmetic.md) is excluded
from every catalogue count.

## Public catalogue

| File | Version | Inspect | Package | Module | Observation |
| --- | --- | --- | --- | --- | --- |
| AbandonedRealms -  Gui Add-on - Tick, affects and map.mpackage | 1 | pass | pass | pass |  |
| AchaeaBeckon.mpackage | 0.2.3 | pass | pass | pass |  |
| AchaeaChatTabs.mpackage | 1.3.3 | pass | pass | pass |  |
| AchaeaHidden.mpackage | 0.4.2 | pass | pass | pass |  |
| AchaeaRestock.mpackage | 0.3.2 | pass | pass | pass |  |
| AchaeaTalismans.mpackage | 0.4.6 | pass | pass | pass |  |
| Achaean System.mpackage | 2.0.183 | pass | failed | failed | Passes with mudlet-mapper.xml preloaded |
| Achaean Time Tracker.mpackage | v1.00.07 | pass | pass | pass |  |
| Afflet.mpackage | 1.0.0 | pass | pass | pass |  |
| Ansalon_Mudlet_Mapper_1.0.4.mpackage | 1.0.4 | pass | pass | pass |  |
| Apocalypse6GUI.mpackage | 1 | pass | pass | pass |  |
| ApocalypseMudletGUI.mpackage | 1 | pass | pass | pass |  |
| ArkadiaInstaller.mpackage | 1.0.0 | pass | pass | pass |  |
| AutoWalkVisualizer.mpackage | 1.0.0 | pass | pass | pass |  |
| BatMap.mpackage | 1.0.2 | pass | pass | pass |  |
| BatSpells.mpackage | 1.0.0 | pass | pass | pass |  |
| BestiaryV2.mpackage | 3 | pass | pass | pass |  |
| CK.mpackage | 25.01.27 | pass | failed | failed | Exit handler references schemna instead of schema |
| Caffeine.mpackage | 1.7.0 | pass | pass | pass |  |
| Carto.mpackage | 1.5.0 | pass | pass | pass |  |
| ChannelHistory.mpackage | 1.0.0 | pass | pass | pass |  |
| Chatter.mpackage | 2.5.0 | pass | pass | pass |  |
| Clicker.mpackage | 2.0.4 | pass | pass | pass |  |
| Clicklet.mpackage | 1.0.0 | pass | pass | pass |  |
| Color copy with mouse for AE Reboot.mpackage | 1 | pass | pass | pass |  |
| Conjuration.mpackage | 1 | pass | pass | pass |  |
| Copier.mpackage | 2.0.1 | pass | pass | pass |  |
| Crisol.mpackage | 1.5 | pass | pass | pass |  |
| DSL PNP 4.mpackage | 1 | pass | pass | pass |  |
| DarkMistsCompanion.mpackage | 1.6.2 | pass | pass | pass |  |
| EMCOChat.mpackage | 2.9.0 | pass | pass | pass |  |
| Edge of Midnight.mpackage | 0.5 | pass | pass | pass |  |
| Emojis.mpackage | 1.7 | pass | pass | pass |  |
| ErionMud-UI.mpackage | 1.3 | pass | pass | pass |  |
| ErionUI 1.0.mpackage | 1.0 | pass | pass | pass |  |
| Explorer.mpackage | 1.4.3 | pass | pass | pass |  |
| FaeCalc v1.00.mpackage | 1.00 | pass | pass | pass |  |
| GUIFlex.mpackage | 1.2 | pass | pass | pass |  |
| Haven Colour Copy.mpackage | 1 | pass | pass | pass |  |
| HelpBrowsinator.mpackage | 1.0.1 | pass | pass | pass |  |
| Highlighter.mpackage | 1.7.0 | pass | pass | pass |  |
| Icesus.mpackage | 1.0.3 | pass | pass | pass |  |
| Ishar.mpackage | 1.17.0 | pass | pass | pass |  |
| LichConnect.mpackage | 2.0 | pass | pass | pass |  |
| LusterniaChatTabs.mpackage | 2.1.0 | pass | pass | pass |  |
| MCVP.mpackage | 2.1.0 | pass | pass | pass |  |
| MDK.mpackage | 2.10.0 | pass | pass | pass |  |
| MMChat.mpackage | 1.1.0 | pass | pass | pass |  |
| MUDKIP_Mud2.mpackage | 1.3.7 | pass | pass | pass |  |
| MapRebalance.mpackage | 1.7.1 | pass | pass | pass |  |
| MedTrade.mpackage | 1.0.1 | pass | pass | pass |  |
| MedUI.mpackage | 2.1.0 | pass | pass | pass |  |
| Mejevsavelnel Database (Aetolia).mpackage | 1.0 | pass | pass | pass |  |
| MoralDecay-GUI.mpackage | 1.0.10 | pass | pass | pass |  |
| Muddler.mpackage | 1.0.2 | pass | pass | pass |  |
| Muddy.mpackage | 1.1.2 | pass | pass | pass |  |
| MudletBusted.mpackage | 2.0.0 | pass | pass | pass |  |
| MudletWTTR.mpackage | 1.0.0 | pass | pass | pass |  |
| MultiBot Core v1.02.mpackage | 1.02 | pass | pass | pass |  |
| MultiBot Core v1.11.mpackage | 1.11 | pass | pass | pass |  |
| MumeSpellTimers.mpackage | 1.1.2 | pass | pass | pass |  |
| Muxlet.mpackage | 2.5.0 | pass | pass | pass |  |
| Myhaven browser.mpackage | 1 | pass | pass | pass |  |
| NumPad.mpackage | 1 | pass | pass | pass |  |
| Orblet.mpackage | 1.0.0 | pass | pass | pass |  |
| PRS.mpackage | 1.8.0 | pass | failed | failed | Needs a map, then references GUI.tabwindow4 before setup |
| PasteAsMUSH.mpackage | 1.0 | pass | pass | pass |  |
| PetriaMapper.mpackage | 2.24 | pass | pass | pass |  |
| ProfileWindow.mpackage | 1.0.0 | pass | pass | pass |  |
| ProgressDisplayinator.mpackage | 1.0.0 | pass | failed | failed | Elapsed time can be zero in the initial rate calculation |
| QuickOutput.mpackage | 1.0.0 | pass | pass | pass |  |
| REPLet.mpackage | 1.1.1 | pass | pass | pass |  |
| ROTD_GUI.mpackage | 2.505112026 | pass | pass | pass |  |
| Recoginator.mpackage | 1.0.0 | pass | pass | pass |  |
| Repeater.mpackage | 2.0.2 | pass | pass | pass |  |
| RetroBootstrap.mpackage | 1 | pass | pass | pass |  |
| RoMMapper.mpackage | 1.1.8 | pass | pass | pass |  |
| STT.mpackage | 1.6.2 | pass | pass | pass |  |
| Sampler.mpackage | 0.1.0 | pass | pass | pass |  |
| ShipDB.mpackage | 1.0.7 | pass | pass | pass |  |
| SpeedWalk.mpackage | 1.0.0 | pass | pass | pass |  |
| Standard-Keypad-Keymap.mpackage | 1 | pass | pass | pass |  |
| Stressinator.mpackage | 2.0.1 | pass | pass | pass |  |
| SunderBashpathinator.mpackage | 1.1.0 | pass | pass | pass |  |
| Sunder_Dashboard.mpackage | 1.2.0 | pass | pass | pass |  |
| SvgLabelsDemo.mpackage | 1.0 | pass | pass | pass |  |
| TelegramConnector.mpackage | 1 | pass | pass | pass |  |
| ThreshBuff.mpackage | 2.2.0 | pass | pass | pass |  |
| ThreshColourPercent.mpackage | 3.0.3 | pass | pass | pass |  |
| ThresholdUI.mpackage | 4.6.1 | pass | pass | pass |  |
| achaea-butterfly-counter.mpackage | 1 | pass | pass | pass |  |
| achaea-crit-counter.mpackage | 1 | pass | pass | pass |  |
| achaea-experience-script.mpackage | 1 | pass | pass | pass |  |
| achaea-fancy-gui.mpackage | 1 | pass | pass | pass |  |
| achaea-gag-smileys-from-weed.mpackage | 1 | pass | pass | pass |  |
| achaea-inventory-organizer.mpackage | 1 | pass | pass | pass |  |
| achaea-iron-realms-map-downloader.mpackage | 1 | pass | pass | pass |  |
| achaea-mapper-capture-window.mpackage | 1 | pass | pass | pass |  |
| achaea-offer-all-script.mpackage | 1 | pass | pass | pass |  |
| achaea-rat-counter.mpackage | 1 | pass | pass | pass |  |
| achaea-room-tracking.mpackage | 1 | pass | pass | pass |  |
| achaea-roulette-counter.mpackage | 1 | pass | pass | pass |  |
| achaea-shard-counter.mpackage | 1 | pass | pass | pass |  |
| achaea-subdivisions-data-collecter.mpackage | 1 | pass | pass | pass |  |
| achaea-svo-inkmiller.mpackage | 1 | pass | pass | pass |  |
| achaea-svo-tarot-inscribing-script.mpackage | 1 | pass | pass | pass |  |
| achaea-travel-script.mpackage | 1 | pass | pass | pass |  |
| achaea-vodun-fashion-counter.mpackage | 1 | pass | pass | pass |  |
| achaean-rewear-script.mpackage | 1 | pass | pass | pass |  |
| adjustable-tabwindows.mpackage | 1 | pass | pass | pass |  |
| agnosticDB.mpackage | 1.0.2 | pass | pass | pass |  |
| akayan-geyser-scripts.mpackage | 1 | pass | pass | pass |  |
| akayan-gui-creator.mpackage | 1 | pass | failed | failed | Passes with Vyzor |
| akayan-ui.mpackage | 1 | pass | failed | failed | Passes with Vyzor |
| alchemy-transmuter-for-svo-achaea.mpackage | 1 | pass | pass | pass |  |
| alertness-parsing-gmcp.mpackage | 1 | pass | pass | pass |  |
| alertness-with-mudlet-mapper-and-gmcp.mpackage | 1 | pass | pass | pass |  |
| aligned-copy.mpackage | 1 | pass | pass | pass |  |
| arkadia.mpackage | 4.115 | pass | pass | pass |  |
| asciiexitcompass.mpackage | 1 | pass | failed | failed | Passes with populated map |
| auto_retype.mpackage | 1.0.1 | pass | pass | pass |  |
| autowalker2.mpackage | 1 | pass | pass | pass |  |
| avatar-mud-package.mpackage | 1 | pass | pass | pass |  |
| basic-archery-for-a-newb.mpackage | 1 | pass | pass | pass |  |
| basic-gathering_refining_cooking-package-achaea.mpackage | 1 | pass | pass | pass |  |
| basic-materia-magica-ui-and-gmcp-mapper.mpackage | 1 | pass | pass | pass |  |
| bfind-scroll-buffer-find.mpackage | 1 | pass | pass | pass |  |
| calendar-for-achaea.mpackage | 1 | pass | pass | pass |  |
| calendar-todo-list.mpackage | 1 | pass | pass | pass |  |
| car-animation.mpackage | 1 | pass | failed | failed | Passes with Vyzor |
| cleftofdimensions.mpackage | 16 | pass | failed | pass | Passes with generic_mapper |
| clickable-urls.mpackage | 1 | pass | pass | pass |  |
| clientside-mxp-demo-scripts.mpackage | 1 | pass | pass | pass |  |
| cmud-map-importer.mpackage | 1 | pass | pass | pass |  |
| coding-minipackage.mpackage | 1 | pass | pass | pass |  |
| cofudlet.mpackage | 1.0.30 | pass | failed | failed | Passes with version 2 configuration database |
| command-line-api.mpackage | 1.1 | pass | pass | pass |  |
| convert-arbitrary-string-to-color-consistently.mpackage | 1 | pass | pass | pass |  |
| convertToUserWindow.mpackage | 1 | pass | pass | pass |  |
| copyToAda.mpackage | 1.0.0 | pass | pass | pass |  |
| copyWithoutNewlines.mpackage | 1.0.0 | pass | pass | pass |  |
| cpc.mpackage | 1 | pass | pass | pass |  |
| cron-daemon.mpackage | 2 | pass | pass | pass |  |
| cssman.mpackage | 1 | pass | pass | pass |  |
| custom-mudlet-speedwalking-package.mpackage | 1 | pass | pass | pass |  |
| dark-theme-for-mudlet.mpackage | 1 | pass | pass | pass |  |
| darmirs-speech-type-package.mpackage | 1 | pass | failed | failed | Passes with spType.save |
| dartmudlet-1.11.1.zip | 1.11.1 | pass | pass | pass |  |
| ddesc_window.mpackage | 1 | pass | pass | pass |  |
| define-english-word-plugin.mpackage | 1 | pass | pass | pass |  |
| delay-scrolling.mpackage | 1.1 | pass | pass | pass |  |
| deleteOldProfiles.mpackage | 5 | pass | pass | pass |  |
| demonhighlighter.mpackage | 1.3.1 | pass | pass | pass |  |
| demonnicAutoWalker.mpackage | 3.5 | pass | pass | pass |  |
| dice.mpackage | 1 | pass | pass | pass |  |
| diku-prompt-handler.mpackage | 1 | pass | pass | pass |  |
| discworldquowmaps.mpackage | 1.2 | pass | pass | pass |  |
| dpstest.mpackage | 0.3.0 | pass | pass | pass |  |
| earthshaker-aetolian-curing-system.mpackage | 1 | pass | failed | failed | Passes with earthshaker.settings |
| echo.mpackage | 2 | pass | pass | pass |  |
| elist-and-vlist-summary-for-achaea.mpackage | 1 | pass | pass | pass |  |
| enable-accessibility.mpackage | 4 | pass | pass | pass |  |
| enemy-highlighter.mpackage | 1 | pass | pass | pass |  |
| exchange-walker-live-3.0.0-live.mpackage | 3.0.1-live | pass | pass | pass |  |
| f2ce-tools.mpackage | 3.4.0 | pass | pass | pass |  |
| favmenu.mpackage | 1 | pass | pass | pass |  |
| fed2ui.mpackage | 3 | pass | pass | pass |  |
| figinator.mpackage | 1.2.0 | pass | pass | pass |  |
| find-alias.mpackage | 1 | pass | pass | pass |  |
| find-rgb-color-of-mud-text.mpackage | 1 | pass | pass | pass |  |
| fishing.mpackage | 1 | pass | pass | pass |  |
| fix-backspaces-in-mud-output.mpackage | 1 | pass | pass | pass |  |
| fix-tabs.mpackage | 1 | pass | pass | pass |  |
| generic_mapper.mpackage | 2.1.33 | pass | pass | pass |  |
| get-wildcards-by-color.mpackage | 1 | pass | pass | pass |  |
| getvalueat.mpackage | 1 | pass | pass | pass |  |
| git-updater.mpackage | 1 | pass | pass | pass |  |
| gmcp-item-tracker.mpackage | 1 | pass | pass | pass |  |
| grep.mpackage | 1.0.0 | pass | pass | pass |  |
| guages-a-collection-of-styled-progress-bars.mpackage | 1 | pass | pass | pass |  |
| gui-drop.mpackage | 1 | pass | pass | pass |  |
| i18n-support-for-mudlet-scripts.mpackage | 1 | pass | pass | pass |  |
| imperium_cal.mpackage | 1.8.32 | pass | pass | pass |  |
| import-maps-generated-by-mapexplorer.mpackage | 1 | pass | pass | pass |  |
| info-here-table.mpackage | 1 | pass | pass | pass |  |
| inventory-lister.mpackage | 1 | pass | pass | pass |  |
| ire-ab-plus.mpackage | 1 | pass | pass | pass |  |
| ire-map-display.mpackage | 1 | pass | pass | pass |  |
| ishtar_cal.mpackage | 1.8.25 | pass | pass | pass |  |
| keypad-keybindings.mpackage | 1 | pass | pass | pass |  |
| logonall_v5.8.2_ClessidraMUD.mpackage | 5.8.2 | pass | pass | pass |  |
| luaunit-for-mudlet.mpackage | 1 | pass | pass | pass |  |
| lusternia-auto-learner.mpackage | 1 | pass | pass | pass |  |
| lusternia-fancy-gui.mpackage | 1 | pass | pass | pass |  |
| mag-mudlet-aardwolf-gui.mpackage | 1 | pass | pass | pass |  |
| mapaddons-safe-delete.mpackage | 1 | pass | pass | pass |  |
| master-spam.mpackage | 1 | pass | pass | pass |  |
| materia-magica-gui.mpackage | 1 | pass | failed | failed | Passes with Vyzor, image path is machine-specific |
| merentha-paths.mpackage | 1.1.3 | pass | pass | pass |  |
| merentha-songs.mpackage | 1.2.5 | pass | pass | pass |  |
| merentha-ui.mpackage | 2.9.10 | pass | pass | pass |  |
| monk-combo-script-achaea.mpackage | 1 | pass | pass | pass |  |
| monk-custom-tekura-combos-achaea.mpackage | 1 | pass | pass | pass |  |
| moving-label-demo.mpackage | 1 | pass | pass | pass |  |
| mp3-player-playlist-manager.mpackage | 1 | pass | failed | failed | Passes with mp3.songPlaylist.lua |
| mpkg.mpackage | 3.5 | pass | pass | pass |  |
| mudlet-base-ui.mpackage | 1.9.14 | pass | pass | pass |  |
| multilingual-keyboad-movement-script.mpackage | 1 | pass | pass | pass |  |
| mush_to_mudlet.mpackage | 1.1 | pass | pass | pass |  |
| name-highlighter-v3.mpackage | 1 | pass | pass | pass |  |
| named-patterns-demo.mpackage | 1 | pass | pass | pass |  |
| nannymud-starter-module.mpackage | 1 | pass | pass | pass |  |
| oo-wrapper-for-mudlet-trigger-objects.mpackage | 1 | pass | pass | pass |  |
| pasek_kalendarz_arkadia.mpackage | 1.6.15 | pass | pass | pass |  |
| performance-package.mpackage | 1 | pass | pass | pass |  |
| plant-harvester-achaea.mpackage | 1 | pass | pass | pass |  |
| qemistry-queue-manager.mpackage | 1 | pass | pass | pass |  |
| quickly-download-packages.mpackage | 1 | pass | pass | pass |  |
| realms-of-despair-ui.mpackage | 1 | pass | pass | pass |  |
| repeat-alias.mpackage | 1 | pass | pass | pass |  |
| retromud-gui.mpackage | 0.0.12 | pass | pass | pass |  |
| retromud-mapper.mpackage | 0.0.28 | pass | pass | pass |  |
| retromud-qol.mpackage | 0.0.10 | pass | pass | pass |  |
| roleplaything.mpackage | 1 | pass | pass | pass |  |
| rop-mudlet-v.1.6.0.mpackage | 1.6.0 | pass | pass | pass |  |
| run-lua-code.mpackage | 6 | pass | pass | pass |  |
| screendump-function.mpackage | 1 | pass | pass | pass |  |
| shattered-isles-mapper.mpackage | 1 | pass | pass | pass |  |
| shaxamm.mpackage | 1.0 | pass | pass | pass |  |
| silmaril.mpackage | 1 | pass | pass | pass |  |
| simple-arithmetic-function.mpackage | 1 | failed | failed | failed | Nested 7z contains only lpeg.dll |
| simple-logger.mpackage | 1 | pass | pass | pass |  |
| simple-mapper.mpackage | 2.1 | pass | pass | pass |  |
| simple-script-for-slothmud-ships.mpackage | 1 | pass | pass | pass |  |
| simutronics-login-for-mudlet-3_0_0-delta.mpackage | 1 | pass | pass | pass |  |
| some-gmcp-events-for-ire-muds.mpackage | 1 | pass | pass | pass |  |
| speedWalkRecorder.mpackage | 2.3 | pass | pass | pass |  |
| stopinator.mpackage | 1 | pass | pass | pass |  |
| tab-chat-and-bars-for-t2t.mpackage | 1 | pass | pass | pass |  |
| tabbed-chat-script.mpackage | 1 | pass | pass | pass |  |
| table-save-load-helper.mpackage | 1 | pass | pass | pass |  |
| tapestries-wixxx-sorter.mpackage | 1 | pass | pass | pass |  |
| text-map-tile-map.mpackage | 1.1 | pass | failed | failed | Passes with mapper.options.lua |
| the-two-towers-exits-window.mpackage | 1 | pass | pass | pass |  |
| timing-framework.mpackage | 1 | pass | pass | pass |  |
| tls-mud-chat.mpackage | 1 | pass | pass | pass |  |
| tracking-script.mpackage | 1 | pass | pass | pass |  |
| transmutation-calculator.mpackage | 1 | pass | pass | pass |  |
| treningi.mpackage | 1.0.12 | pass | pass | pass |  |
| truwer.mpackage | 1.0.12 | pass | pass | pass |  |
| tts-for-cities-of-mdhoria.zip | 1 | pass | pass | pass |  |
| tts-text-to-speech-demo-by-tim.mpackage | 1 | pass | pass | pass |  |
| updated-screendump.mpackage | 1 | pass | pass | pass |  |
| venom-milker.mpackage | 1 | pass | pass | pass |  |
| wait-and-wait-line.mpackage | 1 | pass | pass | pass |  |
| wayfinder-an-alternate-route-finder-package.mpackage | 1 | pass | pass | pass |  |
| wisr-reporter.mpackage | 1 | pass | pass | pass |  |
| xamm-for-coffeemud.mpackage | 1 | pass | pass | pass |  |

## Wiki supplement

| File | Version | Inspect | Package | Module | Observation |
| --- | --- | --- | --- | --- | --- |
| [Discworld-0.2.3.zip](https://wiki.mudlet.org/w/DiscworldUI) | 0.2.3 | pass | pass | pass |  |
| [mudlet-mapper.xml](https://wiki.mudlet.org/w/IRE_mapping_script) | 26.12.1 | pass | pass | pass | Standalone XML |
| [Logger.mpackage](https://wiki.mudlet.org/w/Mudet_logger_package) | 0.6.6 | pass | pass | pass |  |
| [translator.mpackage](https://wiki.mudlet.org/w/MUD_Translator_package) | — | pass | pass | pass |  |
| [vyzor.mpackage](https://wiki.mudlet.org/w/Vyzor) | 4.1.0 | pass | pass | pass |  |
