package me.qeepto.mist;

import android.content.Context;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyPermanentlyInvalidatedException;
import android.security.keystore.KeyProperties;
import android.util.AtomicFile;
import android.util.Base64;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.Key;
import java.security.KeyStore;
import java.security.ProviderException;
import java.security.UnrecoverableKeyException;
import javax.crypto.AEADBadTagException;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.spec.GCMParameterSpec;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * The saved logins, one per game. Android's key store holds the key that encrypts them and does not
 * give it out, also not to this app. The file is in a folder that no backup and no move to a new
 * device includes, where it could not be read anyway.
 */
final class Logins {
    private static final String STORE = "AndroidKeyStore", KEY = "logins", CIPHER = "AES/GCM/NoPadding";

    private Logins() {}

    /** The client has the same limits. */
    static boolean valid(String text) {
        return !text.isBlank() && text.codePointCount(0, text.length()) <= 256 && text.codePoints().noneMatch(Character::isISOControl);
    }

    /** A login belongs to one server. The encryption covers this, so it cannot be used for another. */
    static String server(Game game) {
        return String.join("\n", game.name, game.host, Integer.toString(game.port), game.transport);
    }

    static synchronized boolean has(Context context, Game game) {
        try {
            return !game.transport.equals(Game.SSH) && load(context).has(game.name);
        } catch (IOException error) {
            // Then the client gets the reason.
            return true;
        }
    }

    static synchronized void save(Context context, Game game, String name, String password) throws IOException, GeneralSecurityException {
        try {
            Key key = key();
            if (key == null)
                key = create();
            Cipher cipher = Cipher.getInstance(CIPHER);
            cipher.init(Cipher.ENCRYPT_MODE, key);
            cipher.updateAAD(server(game).getBytes(StandardCharsets.UTF_8));
            byte[] text = new JSONObject().put("name", name).put("password", password).toString().getBytes(StandardCharsets.UTF_8);
            JSONObject entry = new JSONObject()
                    .put("data", Base64.encodeToString(cipher.doFinal(text), Base64.NO_WRAP))
                    .put("iv", Base64.encodeToString(cipher.getIV(), Base64.NO_WRAP));
            store(context, load(context).put(game.name, entry));
        } catch (JSONException error) {
            throw new IllegalStateException(error);
        } catch (ProviderException error) {
            throw new GeneralSecurityException(error);
        }
    }

    static synchronized void forget(Context context, String game) throws IOException {
        JSONObject logins = load(context);
        if (logins.remove(game) != null)
            store(context, logins);
    }

    /** The line for the client: the login, or the reason why there is none. */
    static synchronized String line(Context context, Game game) {
        String problem;
        try {
            return read(context, game);
        } catch (AEADBadTagException | KeyPermanentlyInvalidatedException | JSONException | IllegalArgumentException error) {
            // It can never be read again.
            problem = "Android no longer has the key for it. Enter it again under Sign in by itself.";
            try {
                forget(context, game.name);
            } catch (IOException ignored) {
                // The next start tries again.
            }
        } catch (GeneralSecurityException | IOException | ProviderException error) {
            problem = "Android's key store did not answer. The login stays saved.";
        }
        return "{\"problem\":" + JSONObject.quote(problem) + "}";
    }

    private static String read(Context context, Game game) throws IOException, GeneralSecurityException, JSONException {
        JSONObject entry = load(context).getJSONObject(game.name);
        Key key = key();
        if (key == null)
            throw new KeyPermanentlyInvalidatedException();
        Cipher cipher = Cipher.getInstance(CIPHER);
        cipher.init(Cipher.DECRYPT_MODE, key, new GCMParameterSpec(128, Base64.decode(entry.getString("iv"), Base64.NO_WRAP)));
        cipher.updateAAD(server(game).getBytes(StandardCharsets.UTF_8));
        return new String(cipher.doFinal(Base64.decode(entry.getString("data"), Base64.NO_WRAP)), StandardCharsets.UTF_8);
    }

    private static Key key() throws IOException, GeneralSecurityException {
        KeyStore store = KeyStore.getInstance(STORE);
        store.load(null);
        try {
            return store.getKey(KEY, null);
        } catch (UnrecoverableKeyException error) {
            // This is also what a key store that is only busy throws.
            if (error.getCause() instanceof KeyPermanentlyInvalidatedException lost)
                throw lost;
            throw error;
        }
    }

    private static Key create() throws GeneralSecurityException {
        KeyGenerator generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE);
        generator.init(new KeyGenParameterSpec.Builder(KEY, KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build());
        return generator.generateKey();
    }

    private static AtomicFile file(Context context) {
        return new AtomicFile(new File(context.getNoBackupFilesDir(), "logins"));
    }

    /** A damaged file holds nothing that could still be used. */
    private static JSONObject load(Context context) throws IOException {
        try {
            return new JSONObject(new String(file(context).readFully(), StandardCharsets.UTF_8));
        } catch (FileNotFoundException none) {
            return new JSONObject();
        } catch (JSONException damaged) {
            return new JSONObject();
        }
    }

    private static void store(Context context, JSONObject logins) throws IOException {
        AtomicFile file = file(context);
        FileOutputStream output = file.startWrite();
        try {
            output.write(logins.toString().getBytes(StandardCharsets.UTF_8));
            file.finishWrite(output);
        } catch (IOException error) {
            file.failWrite(output);
            throw error;
        }
    }
}
