package me.qeepto.mist;

import android.util.Xml;
import java.io.IOException;
import java.io.StringReader;
import java.nio.ByteBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.Charset;
import java.nio.charset.StandardCharsets;
import java.util.Locale;
import java.util.Set;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import org.xmlpull.v1.XmlPullParser;
import org.xmlpull.v1.XmlPullParserException;

/**
 * Reads the name, address and port of a MUSHclient world file, and nothing else: such a file can hold a
 * password and scripts. The same rules as {@code worldDraft} of the desktop launcher.
 */
final class World {
    static final int LIMIT = 2 * 1024 * 1024;
    private static final Pattern ENCODING = Pattern.compile("^<\\?xml\\s+version\\s*=\\s*([\"'])1\\.0\\1\\s+encoding\\s*=\\s*([\"'])([A-Za-z0-9_-]+)\\2");
    private static final Set<String> ENCODINGS = Set.of("windows-1250", "windows-1251", "windows-1252", "windows-1253", "windows-1254",
            "windows-1255", "windows-1256", "windows-1257", "windows-1258", "shift_jis", "gbk", "gb18030", "big5", "euc-kr", "koi8-r", "koi8-u");

    private World() {}

    static Game read(byte[] file) throws IOException {
        String text = decode(file).replaceFirst("<!DOCTYPE\\s+muclient\\s*>", "");
        String upper = text.toUpperCase(Locale.ROOT);
        if (file.length > LIMIT || upper.contains("<!DOCTYPE") || upper.contains("<!ENTITY"))
            throw wrong();
        Game game = null;
        try {
            XmlPullParser xml = Xml.newPullParser();
            xml.setInput(new StringReader(text));
            xml.nextTag();
            xml.require(XmlPullParser.START_TAG, "", "muclient");
            // To the end, so that a file that is cut off is refused.
            while (xml.next() != XmlPullParser.END_DOCUMENT) {
                // Each level makes the parser of Android slower.
                if (xml.getDepth() > 32)
                    throw wrong();
                if (xml.getEventType() != XmlPullParser.START_TAG || xml.getDepth() != 2 || !xml.getName().equals("world"))
                    continue;
                if (game != null)
                    throw wrong();
                game = new Game();
                game.transport = Game.TELNET;
                game.host = value(xml, "site");
                game.name = value(xml, "name");
                String port = value(xml, "port");
                game.port = port.matches("\\d{1,5}") ? Integer.parseInt(port) : 0;
            }
        } catch (XmlPullParserException | RuntimeException error) {
            // Android throws the second for a name such as x:y without its xmlns:x.
            throw wrong();
        }
        if (game == null)
            throw wrong();
        if (game.serverProblem() != null)
            throw wrong();
        return game;
    }

    private static IOException wrong() {
        return new IOException("not an .mcl file with an address");
    }

    private static String value(XmlPullParser xml, String name) {
        String value = xml.getAttributeValue(null, name);
        return value == null ? "" : value.trim();
    }

    private static String decode(byte[] file) throws IOException {
        int mark = file.length < 2 ? 0 : (file[0] & 255) << 8 | file[1] & 255;
        if (mark == 0xfffe || mark == 0xfeff)
            return strict(file, StandardCharsets.UTF_16);
        // MUSHclient can write a Latin-1 header even on UTF-8 worlds.
        try {
            String text = strict(file, StandardCharsets.UTF_8);
            return text.startsWith("\ufeff") ? text.substring(1) : text;
        } catch (CharacterCodingException error) {
            Matcher header = ENCODING.matcher(new String(file, 0, Math.min(file.length, 512), StandardCharsets.ISO_8859_1));
            if (!header.find())
                throw wrong();
            String name = header.group(3).toLowerCase(Locale.ROOT).replaceFirst("^cp(125\\d)$", "windows-$1").replace("shift-jis", "shift_jis");
            if (name.equals("iso-8859-1"))
                name = "windows-1252";
            if (!ENCODINGS.contains(name))
                throw wrong();
            return strict(file, Charset.forName(name));
        }
    }

    private static String strict(byte[] file, Charset charset) throws CharacterCodingException {
        return charset.newDecoder().decode(ByteBuffer.wrap(file)).toString();
    }
}
