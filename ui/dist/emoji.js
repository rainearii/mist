"use strict";
// The emoji button beside Send. Picking one only types it into the command field.
var EmojiPicker;
(function (EmojiPicker) {
    // One string per group: "emoji words to find it by|emoji words|...". All are in Unicode 13 or
    // older, so the emoji font of Windows 10 has them. No flags: Windows does not draw them.
    const groups = [
        ["Smileys", "😀 grinning happy smile|😃 smiling open mouth happy smile|😄 smiling open mouth smiling eyes happy smile|" +
                "😁 grinning smiling eyes grin|😆 smiling open mouth tightly closed eyes haha laugh|" +
                "😅 smiling open mouth cold sweat phew nervous laugh|😂 tears joy lol laugh cry|🤣 rolling on floor laughing rofl lmao laugh|" +
                "🙂 slightly smiling smile happy|🙃 upside down silly|😉 winking wink|😊 smiling smiling eyes blush happy|😇 smiling halo|" +
                "🥰 smiling smiling eyes three hearts love|😍 smiling heart shaped eyes love|🤩 grinning star eyes|😘 throwing a kiss|" +
                "😗 kissing|😚 kissing closed eyes|😙 kissing smiling eyes|🥲 smiling tear|😋 savouring delicious food|😛 stuck out tongue|" +
                "😜 stuck out tongue winking eye|🤪 grinning large small eye|😝 stuck out tongue tightly closed eyes|🤑 money mouth|🤗 hugging|" +
                "🤭 smiling smiling eyes hand covering mouth|🤫 finger covering closed lips|🤔 thinking think hmm|🤐 zipper mouth|" +
                "🤨 eyebrow raised|😐 neutral|😑 expressionless|😶 without mouth|😏 smirking|😒 unamused|🙄 rolling eyes eye roll|😬 grimacing|" +
                "🤥 lying|😌 relieved|😔 pensive|😪 sleepy|🤤 drooling|😴 sleeping sleep zzz|😷 medical mask|🤒 thermometer|🤕 head bandage|" +
                "🤢 nauseated|🤮 open mouth vomiting|🤧 sneezing|🥵 overheated|🥶 freezing|🥴 uneven eyes wavy mouth|😵 dizzy|" +
                "🤯 shocked exploding head|🤠 cowboy hat|🥳 party horn party hat birthday|🥸 disguised|😎 smiling sunglasses cool|🤓 nerd|" +
                "🧐 monocle|😕 confused|😟 worried|🙁 slightly frowning|😮 open mouth|😯 hushed|😲 astonished|😳 flushed|" +
                "🥺 pleading eyes please beg|😦 frowning open mouth|😧 anguished|😨 fearful|😰 open mouth cold sweat|" +
                "😥 disappointed but relieved|😢 crying sad cry|😭 loudly crying sad cry sob|😱 screaming in fear scared scream|😖 confounded|" +
                "😣 persevering|😞 disappointed|😓 cold sweat|😩 weary|😫 tired|🥱 yawning|😤 look triumph|😡 pouting angry mad|😠 angry mad|" +
                "🤬 serious symbols covering mouth swear angry|😈 smiling horns devil evil|👿 imp devil evil|💀 skull dead death|" +
                "💩 pile poo poop|🤡 clown|👹 japanese ogre|👺 japanese goblin|👻 ghost|👽 extraterrestrial alien|👾 alien monster|🤖 robot|" +
                "☠️ skull crossbones dead poison pirate death"],
        ["People", "👋 waving hand hello hi bye wave|🤚 raised back hand|✋ raised hand|🖖 raised hand part between middle ring fingers|" +
                "👌 ok hand|🤌 pinched fingers|🤏 pinching hand|🤞 hand index middle fingers crossed luck|🤟 i love you hand|🤘 horns|" +
                "🤙 call me hand|👈 left pointing backhand index|👉 right pointing backhand index|👆 up pointing backhand index|" +
                "👇 down pointing backhand index|👍 thumbs up yes ok good like|👎 thumbs down no bad dislike|✊ raised fist|👊 fisted hand|" +
                "🤛 left facing fist|🤜 right facing fist|👏 clapping hands clap applause|🙌 raising both hands in celebration|👐 open hands|" +
                "🤲 palms up together|🤝 handshake deal|🙏 folded hands please thanks pray|💪 flexed biceps strong muscle|🦾 mechanical arm|" +
                "👂 ear|👃 nose|🧠 brain|👀 eyes look|👅 tongue|👄 mouth|👶 baby|🧒 child|👦 boy|👧 girl|🧑 adult|👨 man|👩 woman|🧓 older adult|" +
                "👴 older man|👵 older woman|👮 police officer|💂 guardsman|🥷 ninja|👷 construction worker|🤴 prince|👸 princess|" +
                "🧙 mage wizard witch magic|🧚 fairy|🧛 vampire|🧜 merperson|🧝 elf|🧞 genie|🧟 zombie undead|🦸 superhero|🦹 supervillain|" +
                "💃 dancer|🕺 man dancing|🏃 runner run flee|🚶 pedestrian|🧎 kneeling|🤷 shrug dunno|🤦 palm facepalm|🙋 happy raising hand|" +
                "🙇 bowing deeply|👥 busts in silhouette|👣 footprints|✌️ victory hand"],
        ["Animals", "🐵 monkey|🐒 monkey|🦍 gorilla|🐶 dog|🐕 dog|🐩 poodle|🐺 wolf|🦊 fox|🦝 raccoon|🐱 cat|🐈 cat|🦁 lion|🐯 tiger|🐅 tiger|🐴 horse|" +
                "🐎 horse|🦄 unicorn|🦓 zebra|🦌 deer|🦬 bison|🐮 cow|🐂 ox|🐷 pig|🐗 boar|🐏 ram|🐑 sheep|🐐 goat|🐪 dromedary camel|🐘 elephant|" +
                "🦣 mammoth|🐭 mouse|🐀 rat|🐹 hamster|🐰 rabbit|🦔 hedgehog|🦇 bat|🐻 bear|🐨 koala|🐼 panda|🦡 badger|🐔 chicken|🐓 rooster|" +
                "🐣 hatching chick|🐦 bird|🐧 penguin|🦅 eagle|🦆 duck|🦢 swan|🦉 owl|🦚 peacock|🦜 parrot|🐸 frog|🐊 crocodile|🐢 turtle|🦎 lizard|" +
                "🐍 snake|🐲 dragon|🐉 dragon|🦕 sauropod|🦖 t rex|🐳 spouting whale|🐋 whale|🐬 dolphin|🦭 seal|🐟 fish|🐠 tropical fish|🐡 blowfish|" +
                "🦈 shark|🐙 octopus|🐚 spiral shell|🐌 snail|🦋 butterfly|🐛 bug|🐜 ant|🐝 honeybee|🐞 lady beetle|🦗 cricket|🦂 scorpion|" +
                "🦟 mosquito|🌹 rose|🌻 sunflower|🌲 evergreen tree|🌳 deciduous tree|🌴 palm tree|🌵 cactus|🌿 herb|🍀 four leaf clover luck|" +
                "🍁 maple leaf|🍂 fallen leaf|🍄 mushroom|🕷️ spider|🕸️ spider web"],
        ["Food", "🍇 grapes|🍉 watermelon|🍊 tangerine|🍋 lemon|🍌 banana|🍍 pineapple|🍎 red apple|🍐 pear|🍑 peach|🍒 cherries|🍓 strawberry|" +
                "🥝 kiwifruit|🍅 tomato|🥥 coconut|🥑 avocado|🍆 aubergine|🥔 potato|🥕 carrot|🌽 ear maize|🥒 cucumber|🥦 broccoli|🧄 garlic|" +
                "🧅 onion|🥜 peanuts|🌰 chestnut|🍞 bread|🥐 croissant|🥖 baguette bread|🥨 pretzel|🧀 cheese wedge|🍖 meat on bone|🍗 poultry leg|" +
                "🥩 cut meat|🥓 bacon|🍔 hamburger|🍟 french fries|🍕 slice pizza|🌭 hot dog|🥪 sandwich|🌮 taco|🌯 burrito|🥚 egg|🍳 cooking|" +
                "🍲 pot food|🥣 bowl spoon|🥗 green salad|🍿 popcorn|🧂 salt shaker|🍜 steaming bowl|🍝 spaghetti|🍣 sushi|🍤 fried shrimp|🦀 crab|" +
                "🦞 lobster|🍦 soft ice cream|🍩 doughnut|🍪 cookie|🎂 birthday cake|🍰 shortcake|🧁 cupcake|🥧 pie|🍫 chocolate bar|🍬 candy|" +
                "🍯 honey pot|🥛 glass milk|🍵 teacup without handle|🍶 sake bottle cup|🍾 bottle popping cork|🍷 wine glass drink tavern|" +
                "🍸 cocktail glass|🍹 tropical drink|🍺 beer mug ale drink|🍻 clinking beer mugs cheers ale drink|" +
                "🥂 clinking glasses cheers toast|🥃 tumbler glass|🌶️ hot pepper"],
        ["Things", "🏹 bow arrow archery ranger|🪓 axe|🔪 hocho|🪃 boomerang|🔨 hammer|🔧 wrench|🔩 nut bolt|🪚 carpentry saw|🧲 magnet|🧰 toolbox|" +
                "🪜 ladder|🔮 crystal ball magic|🪄 magic wand wizard|🧿 nazar amulet|🎲 game die dice roll luck|🧩 jigsaw puzzle piece|" +
                "🎯 direct hit|🎮 video game|🎭 performing arts|🎨 artist palette|🎵 musical note|🎶 multiple musical notes|🎤 microphone|" +
                "🎸 guitar|🎻 violin|🥁 drum drumsticks|📯 postal horn|🎺 trumpet|🎉 party popper congrats hooray|🎊 confetti ball party|" +
                "🎁 wrapped present|🎈 balloon|🎃 jack o lantern|🎆 fireworks|🏆 trophy|🏅 sports medal|🥇 first place medal|" +
                "👑 crown king queen royal|💍 ring|💎 gem stone diamond jewel|💰 money bag gold loot|🪙 coin gold money|💼 briefcase|" +
                "🎒 school satchel|🧪 test tube|📜 scroll quest map|📖 open book|📚 books|📝 memo|📌 pushpin|📎 paperclip|🔑 key|🔒 lock|" +
                "🔓 open lock|🔔 bell|🔦 electric torch|💡 electric light bulb|🧭 compass|⌛ hourglass|⏰ alarm clock|💣 bomb boom|🔥 fire hot lit|" +
                "💧 droplet|🧵 spool thread|🧶 ball yarn|👕 t shirt|👗 dress|👢 womans boots|🎩 top hat|🪖 military helmet|🧤 gloves|📦 package|" +
                "⚓ anchor ship harbour|🪝 hook|🪤 mouse trap|🧹 broom|🛒 shopping trolley|💊 pill|🩹 adhesive bandage|" +
                "⚔️ crossed swords fight battle sword|🗡️ dagger knife sword stab|🛡️ shield defend|🗝️ old key unlock|⚙️ gear|🕯️ candle|" +
                "⚰️ coffin dead death|⚖️ scales|✉️ envelope"],
        ["Places", "🌍 earth globe europe africa|🌙 crescent moon|🌞 sun|⭐ medium star|🌟 glowing star|🌠 shooting star|🌈 rainbow|" +
                "⛅ sun behind cloud|🌀 cyclone|⚡ high voltage lightning zap|⛄ snowman without snow|🌊 water wave sea ocean tsunami|" +
                "🌋 volcano|🗻 mount fuji|🏠 house building|🏡 house garden|🏰 european castle|🏯 japanese castle|⛪ church|🕌 mosque|" +
                "🗼 tokyo tower|🗿 moyai|⛲ fountain|⛺ tent|🌅 sunrise|🌃 night stars|🌆 cityscape at dusk|🌉 bridge at night|🎪 circus tent|" +
                "🎡 ferris wheel|🚀 rocket|🛸 flying saucer|🚂 steam locomotive|🚗 automobile|🚲 bicycle|⛵ sailboat boat sail ship|🚢 ship boat|" +
                "🛶 canoe|🛖 hut|🚪 door|🪑 chair|🛏️ bed|☀️ black sun rays sunny|☁️ cloud|❄️ snowflake snow cold ice|🏔️ snow capped mountain|" +
                "⛰️ mountain|🏝️ desert island beach|🏛️ classical building"],
        ["Symbols", "💔 broken heart sad love|💕 two hearts|💖 sparkling heart|💘 heart arrow|💙 blue heart|💚 green heart|💛 yellow heart|" +
                "🧡 orange heart|💜 purple heart|🖤 black heart|🤍 heart|🤎 brown heart|💯 hundred points perfect|💢 anger|" +
                "💥 collision boom explosion|💫 dizzy|💦 splashing sweat|💨 dash|💬 speech balloon|💭 thought balloon|💤 sleeping sleep tired|" +
                "✨ sparkles|✅ check mark yes done ok|❌ cross mark no wrong|❎ negative squared cross mark|" +
                "❓ black question mark ornament what|❗ exclamation mark important|🚫 no entry|🔴 large red circle|🟠 large orange circle|" +
                "🟡 large yellow circle|🟢 large green circle|🔵 large blue circle|🟣 large purple circle|⚫ medium black circle|" +
                "⚪ medium circle|🔺 up pointing red triangle|🔻 down pointing red triangle|🆗 squared ok|🆕 squared new|🆘 squared sos|" +
                "🔁 clockwise rightwards leftwards open circle arrows|🔊 speaker three sound waves|🔇 speaker cancellation stroke|" +
                "❤️ black heart love|☮️ peace|☯️ yin yang|⚠️ warning|➡️ black rightwards arrow|⬅️ leftwards black arrow|" +
                "⬆️ upwards black arrow|⬇️ downwards black arrow|✔️ check mark|♻️ black universal recycling"],
    ].map(([name, list]) => [name, list.split("|").map(item => {
            const space = item.indexOf(" ");
            return { text: item.slice(0, space), words: item.slice(space + 1) };
        })]);
    const all = groups.flatMap(([, list]) => list);
    const columns = 8;
    // Kept while the window is open. It starts with a few that suit most games.
    const recent = ["🙂", "😂", "👍", "❤\ufe0f", "🔥", "⚔\ufe0f", "🍺", "🎉"];
    function entries() { return all; }
    EmojiPicker.entries = entries;
    /// Emoji whose words start with every word typed.
    function search(query) {
        const wanted = query.toLowerCase().split(/\s+/).filter(Boolean);
        return all.filter(({ words }) => wanted.every(word => (" " + words).includes(" " + word)));
    }
    EmojiPicker.search = search;
    /// Only these two of the encodings on offer have emoji.
    function carries(encoding) { return /^(utf-8|gb18030)$/i.test(encoding); }
    EmojiPicker.carries = carries;
    function start(button, panel, host) {
        let group = 0;
        const close = (focusLine = false) => {
            if (panel.hidden)
                return;
            panel.hidden = true;
            panel.replaceChildren();
            button.setAttribute("aria-expanded", "false");
            if (focusLine)
                host.insert("");
        };
        const pick = (text) => {
            const at = recent.indexOf(text);
            recent.splice(at < 0 ? recent.length - 1 : at, 1);
            recent.unshift(text);
            close();
            host.insert(text);
        };
        const grid = (list) => {
            const node = document.createElement("div");
            node.className = "emoji-grid";
            for (const { text, words } of list) {
                const choice = document.createElement("button");
                choice.type = "button";
                choice.textContent = text;
                choice.title = words;
                choice.setAttribute("aria-label", words);
                choice.onclick = () => pick(text);
                node.append(choice);
            }
            return node;
        };
        const label = (english) => {
            const node = document.createElement("div");
            node.className = "emoji-name";
            node.textContent = host.text(english);
            return node;
        };
        const open = () => {
            const input = document.createElement("input");
            input.id = "emoji-search";
            input.type = "text";
            input.maxLength = 40;
            input.autocomplete = "off";
            input.spellcheck = false;
            input.placeholder = host.text("Search emoji");
            input.setAttribute("aria-label", input.placeholder);
            const body = document.createElement("div");
            const show = () => {
                if (input.value.trim()) {
                    const found = search(input.value);
                    const list = grid(found);
                    list.classList.add("emoji-scroll");
                    body.replaceChildren(found.length ? list : label("No emoji found"));
                    return;
                }
                const tabs = document.createElement("div");
                tabs.className = "emoji-tabs";
                groups.forEach(([name, list], index) => {
                    const tab = document.createElement("button");
                    tab.type = "button";
                    tab.textContent = list[0].text;
                    tab.title = host.text(name);
                    tab.setAttribute("aria-label", tab.title);
                    tab.setAttribute("aria-pressed", String(index === group));
                    tab.onclick = () => {
                        group = index;
                        show();
                        body.querySelectorAll(".emoji-tabs button")[index].focus();
                    };
                    tabs.append(tab);
                });
                const list = grid(groups[group][1]);
                list.classList.add("emoji-scroll");
                body.replaceChildren(label("Recent"), grid(recent.map(text => all.find(entry => entry.text === text))), tabs, label(groups[group][0]), list);
            };
            input.oninput = event => { event.stopPropagation(); show(); };
            show();
            panel.replaceChildren(input, body);
            panel.hidden = false;
            button.setAttribute("aria-expanded", "true");
            input.focus();
        };
        button.onclick = () => panel.hidden ? open() : close(true);
        // Enter here must not send the command line, which this panel is part of.
        panel.onkeydown = event => {
            if (event.isComposing)
                return;
            const buttons = [...panel.querySelectorAll(".emoji-grid button")];
            const at = buttons.indexOf(document.activeElement);
            const inSearch = document.activeElement?.id === "emoji-search";
            if (event.key === "Escape")
                close(true);
            else if (event.key === "Enter" && inSearch) {
                if (document.activeElement.value.trim())
                    buttons[0]?.click();
            }
            else if (event.key === "ArrowDown" && inSearch)
                buttons[0]?.focus();
            else if (at >= 0 && event.key.startsWith("Arrow")) {
                const step = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -columns, ArrowDown: columns }[event.key];
                if (at + step < 0)
                    panel.querySelector("#emoji-search").focus();
                else
                    buttons[Math.min(at + step, buttons.length - 1)].focus();
            }
            else
                return;
            event.preventDefault();
        };
        document.addEventListener("pointerdown", event => {
            if (!panel.contains(event.target) && !button.contains(event.target))
                close();
        }, true);
        return (state) => {
            button.hidden = !state.encoding || !carries(state.encoding);
            button.disabled = state.off;
            if (button.hidden || button.disabled)
                close();
        };
    }
    EmojiPicker.start = start;
})(EmojiPicker || (EmojiPicker = {}));
