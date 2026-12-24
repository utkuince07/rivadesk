// 9 haneli kimlik <-> cihaz anahtarı. Hiçbir şey saklanmaz: hepsi KIMLIK_ANAHTARI ortam
// değişkeninden hesaplanır. Bu değişken değişirse bütün kimlikler değişir.
//   POST {"token": "<64 onaltılık>"}  -> {"id": 123456789, "key": "<özel anahtar>"}
//   GET  ?id=123456789                -> {"node": "<açık anahtar>"}
// Özel anahtarı bilmek oturumu açtırmaz ya da okutmaz: parola iki uç arasında SPAKE2 ile
// doğrulanır ve trafik ondan türeyen anahtarla ayrıca şifrelenir (src/crypto.rs).
import { createHmac, createPrivateKey, createPublicKey } from "node:crypto";

const PKCS8 = Buffer.from("302e020100300506032b657004220420", "hex");

const mac = (secret, label, value) =>
  createHmac("sha256", secret).update(`rivadesk ${label}\n${value}`).digest();

export function assign(secret, token) {
  const id = 100_000_000 + Number(mac(secret, "kimlik", token).readBigUInt64BE() % 900_000_000n);
  return { id, key: mac(secret, "anahtar", id).toString("hex") };
}

export function lookup(secret, id) {
  const der = Buffer.concat([PKCS8, mac(secret, "anahtar", id)]);
  const pub = createPublicKey(createPrivateKey({ key: der, format: "der", type: "pkcs8" }));
  return { node: pub.export({ format: "der", type: "spki" }).subarray(-32).toString("hex") };
}

export default function handler(req, res) {
  res.setHeader("Cache-Control", "no-store");
  const secret = process.env.KIMLIK_ANAHTARI ?? "";
  if (secret.length < 32) return res.status(503).json({ hata: "KIMLIK_ANAHTARI ayarlanmamış" });
  if (req.method === "POST") {
    let token;
    try {
      token = req.body?.token;
    } catch {
      // Bozuk JSON
    }
    if (typeof token !== "string" || !/^[0-9a-f]{64}$/.test(token)) {
      return res.status(400).json({ hata: "geçersiz istek" });
    }
    return res.status(200).json(assign(secret, token));
  }
  if (req.method === "GET") {
    const id = String(req.query.id ?? "");
    if (!/^[1-9][0-9]{8}$/.test(id)) return res.status(400).json({ hata: "geçersiz kimlik" });
    res.setHeader("Cache-Control", "public, max-age=0, s-maxage=3600");
    return res.status(200).json(lookup(secret, id));
  }
  res.setHeader("Allow", "GET, POST");
  return res.status(405).json({ hata: "geçersiz yöntem" });
}
