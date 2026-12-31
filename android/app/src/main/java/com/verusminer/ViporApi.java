package com.verusminer;

import org.json.JSONObject;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.net.HttpURLConnection;
import java.net.URL;
import java.net.URLEncoder;

/**
 * Minimal client for VIPoR's public REST API (https://restapi.vipor.net).
 *
 * Endpoints used:
 *   GET /api/pools/verus/miners/{wallet}  -> account balances + worker hashrates
 *   GET /api/pools/verus                  -> pool and network statistics
 */
final class ViporApi {
    static final String BASE_URL = "https://restapi.vipor.net/api/pools/verus";

    private ViporApi() {}

    /** Strip a ".worker" suffix from a stratum login to obtain the wallet address. */
    static String normalizeWallet(String login) {
        String w = login == null ? "" : login.trim();
        int dot = w.indexOf('.');
        if (dot > 0) {
            w = w.substring(0, dot);
        }
        return w;
    }

    static JSONObject fetchAccount(String walletAddress) throws Exception {
        String wallet = normalizeWallet(walletAddress);
        if (wallet.isEmpty()) {
            throw new IOException("alamat wallet kosong");
        }
        String url = BASE_URL + "/miners/" + URLEncoder.encode(wallet, "UTF-8");
        return getJson(url);
    }

    static JSONObject fetchPool() throws Exception {
        return getJson(BASE_URL);
    }

    private static JSONObject getJson(String urlStr) throws Exception {
        HttpURLConnection conn = null;
        try {
            URL url = new URL(urlStr);
            conn = (HttpURLConnection) url.openConnection();
            conn.setRequestMethod("GET");
            conn.setConnectTimeout(15000);
            conn.setReadTimeout(20000);
            conn.setInstanceFollowRedirects(true);
            conn.setRequestProperty("Accept", "application/json");
            conn.setRequestProperty("User-Agent", "VerusMiner-Android/0.1");

            int code = conn.getResponseCode();
            InputStream stream = (code >= 200 && code < 300)
                    ? conn.getInputStream()
                    : conn.getErrorStream();
            String body = readAll(stream);
            if (code < 200 || code >= 300) {
                String detail = body == null ? "" : body.trim();
                if (detail.length() > 160) {
                    detail = detail.substring(0, 160) + "...";
                }
                throw new IOException("HTTP " + code + (detail.isEmpty() ? "" : ": " + detail));
            }
            if (body == null || body.trim().isEmpty()) {
                throw new IOException("respons kosong dari server");
            }
            return new JSONObject(body);
        } finally {
            if (conn != null) {
                conn.disconnect();
            }
        }
    }

    private static String readAll(InputStream stream) throws IOException {
        if (stream == null) {
            return null;
        }
        StringBuilder sb = new StringBuilder();
        try (BufferedReader reader = new BufferedReader(new InputStreamReader(stream, "UTF-8"))) {
            char[] buf = new char[8192];
            int n;
            while ((n = reader.read(buf)) != -1) {
                sb.append(buf, 0, n);
            }
        }
        return sb.toString();
    }
}
