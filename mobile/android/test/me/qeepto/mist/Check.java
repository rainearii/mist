package me.qeepto.mist;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import org.json.JSONException;

/** Checks that need Android's own parsers. {@code test_device.py} runs them on a device, outside the app. */
final class Check {
    private Check() {}

    private static String world(String attributes, String inside) {
        return "<?xml version=\"1.0\" encoding=\"iso-8859-1\"?>\n<!DOCTYPE muclient>\n<muclient>\n<world " + attributes + ">" + inside
                + "</world>\n</muclient>\n";
    }

    private static void expect(String what, boolean read, String file) {
        String result;
        try {
            Game game = World.read(file.getBytes(StandardCharsets.UTF_8));
            result = read && game.name.equals("Harbor") && game.host.equals("game.example") && game.port == 4000 ? "ok" : "WRONG: read";
        } catch (IOException error) {
            result = read ? "WRONG: refused" : "ok";
        } catch (RuntimeException error) {
            result = "WRONG: " + error;
        }
        System.out.println(what + ": " + result);
    }

    public static void main(String[] arguments) {
        String good = "name=\"Harbor\" site=\"game.example\" port=\"4000\"";
        expect("world", true, world(good, "<triggers><trigger/></triggers>"));
        expect("two ports", false, world(good.replace("example", "example:99"), ""));
        expect("unknown prefix", false, world(good + " x:y=\"1\"", ""));
        expect("empty prefix", false, world(good + " :password=\"x\"", ""));
        long start = System.nanoTime();
        expect("nested world", false, world(good, "<a>".repeat(30_000) + "</a>".repeat(30_000)));
        System.out.println("nested world in time: " + (System.nanoTime() - start < 500_000_000L ? "ok" : "WRONG"));
        String nested = "ok";
        try {
            MuIndex.parsed("{\"endpoints\":" + "[".repeat(2_000_000));
            nested = "WRONG: read";
        } catch (JSONException error) {
            // As for any other damaged answer.
        } catch (StackOverflowError error) {
            nested = "WRONG: " + error;
        }
        System.out.println("nested answer: " + nested);
        MuIndex.keep("?language=English", "list", 1000);
        MuIndex.keep("/game", "page", 1000);
        boolean kept = "list".equals(MuIndex.kept("?language=English", 1000 + MuIndex.FRESH - 1)) && MuIndex.kept("?language=German", 1000) == null
                && MuIndex.kept("/game", 1000) == null && MuIndex.kept("?language=English", 1000 + MuIndex.FRESH) == null;
        System.out.println("lists kept for an hour: " + (kept ? "ok" : "WRONG"));
        System.out.println("done");
    }
}
