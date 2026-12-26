# Rilis

Bagian ini untuk Mac. Windows ada [di bawah](#windows).

Urutannya: aplikasinya dulu, baru ekstensinya. Halaman ekstensi mengarahkan orang ke halaman Releases di GitHub, jadi file `.dmg` harus sudah bisa diunduh.

Tidak ada password atau token yang ditulis di repo ini. Sertifikat dan login notarization disimpan di Keychain, token Open VSX diketik sendiri di Terminal.

## Disiapkan sekali

### Apple

1. Ikut [Apple Developer Program](https://developer.apple.com/programs/enroll/) (99 dolar AS per tahun, sebagai perorangan). Team gratis bawaan Xcode tidak bisa membuat sertifikat Developer ID. Nama asli pemilik akun akan terlihat di tanda tangan aplikasi.
2. Buat sertifikatnya: Xcode → Settings → Accounts → pilih team → Manage Certificates → **+** → **Developer ID Application**. Cek hasilnya:

   ```sh
   security find-identity -v -p codesigning
   ```

3. Buat app-specific password di [account.apple.com](https://account.apple.com) → Sign-In and Security, lalu simpan ke Keychain. Perintah ini menanyakan password-nya, jadi jangan ditulis di perintahnya:

   ```sh
   xcrun notarytool store-credentials env-manager --apple-id EMAIL_APPLE --team-id TEAM_ID
   ```

   `TEAM_ID` adalah kode di dalam kurung pada nama sertifikat Developer ID.

### Open VSX (Antigravity dan editor lain)

1. Buat [akun Eclipse](https://accounts.eclipse.org/user/register). Isi *GitHub Username* dengan akun GitHub yang dipakai di Open VSX.
2. Masuk ke [open-vsx.org](https://open-vsx.org) dengan GitHub, buka Settings → *Log in with Eclipse*, lalu baca dan setujui Publisher Agreement.

Token tidak diperlukan. File ekstensinya di-upload lewat [halaman Publish](https://open-vsx.org/publish), dan namespace `bhagaskuro` dibuat otomatis dari nama akun GitHub saat upload pertama.

Terbitkan di Open VSX dulu, baru di VS Code Marketplace. Kalau ekstensinya sudah ada di Marketplace, Open VSX hanya menerima upload dari *owner* namespace, sedangkan upload pertama cuma memberi hak *contributor*. Jadi sebelum versi kedua, minta dulu [hak owner](https://github.com/EclipseFdn/open-vsx.org/wiki/Managing-Namespaces).

### VS Code Marketplace

Masuk ke [halaman publisher](https://marketplace.visualstudio.com/manage) dengan akun Microsoft, lalu buat publisher dengan ID `bhagaskuro`. ID itu harus sama dengan `publisher` di `extension/package.json`. Token tidak diperlukan, karena file ekstensinya di-upload lewat halaman yang sama.

## Setiap rilis

1. Naikkan `version` di `package.json` dan `src-tauri/Cargo.toml`. Kalau ekstensinya berubah, naikkan juga di `extension/package.json`. Lalu commit dan push.
2. Bangun `.dmg`-nya:

   ```sh
   npm run release
   ```

   Skrip ini menjalankan semua tes, membangun aplikasi untuk Mac Apple silicon dan Intel, menandatanganinya, mengirimnya ke Apple untuk notarization, lalu menaruh hasilnya di `release/`. Kalau ada yang kurang, skripnya berhenti dan menyebutkan apa.
3. Unduh atau kirim `.dmg` itu ke Mac lain, lalu coba buka. Seharusnya tidak ada peringatan selain pertanyaan biasa untuk file dari internet.
4. Terbitkan di GitHub (ganti versinya):

   ```sh
   gh release create v0.1.1 release/Environment-Manager-0.1.1.dmg --target main --title "Environment Manager 0.1.1" --generate-notes
   ```

5. Kalau ekstensinya berubah, terbitkan juga. File-nya `extension/env-manager.vsix`, sama dengan yang ada di dalam aplikasi.
   - **Open VSX:** upload file itu di [halaman Publish](https://open-vsx.org/publish).
   - **VS Code Marketplace:** upload file itu di [halaman publisher](https://marketplace.visualstudio.com/manage). Untuk versi baru, pilih *Update* di menu ekstensinya.

## Rilis tanpa notarization

Cara ini dipakai sejak versi 0.1.0, supaya tidak perlu membayar Apple. Bagian Apple di atas dilewati, dan `.dmg`-nya dibangun dengan:

```sh
npm run release -- --local
```

Hasilnya bertanda tangan ad-hoc. Di Mac ini bisa langsung dipakai. Kalau diunduh orang lain, macOS menolaknya sampai mereka mengizinkannya sendiri di System Settings → Privacy & Security. Tanda tangannya juga berubah di setiap versi, jadi setelah setiap update macOS bertanya lagi soal akses ke Keychain. Petunjuknya ada di `README.md`, dan harus ada juga di catatan rilisnya bersama SHA-256 yang dicetak skrip.

## Windows

Belum pernah dirilis. Installer-nya dibuat GitHub Actions di setiap push, dan bisa diunduh dari halaman run-nya sebagai artifact `windows-installer`. Isinya `Environment Manager_<versi>_x64-setup.exe` dan foto layar dari pengecekan otomatis.

Sebelum rilis pertama, coba installer itu di PC Windows sungguhan. Daftarnya ada di tahap 5 [PLAN.md](PLAN.md).

Installer-nya tidak ditandatangani, karena sertifikatnya berbayar. Saat dibuka, SmartScreen menampilkan *Windows protected your PC*, dan orang harus memilih *More info* lalu *Run anyway*. Tulis itu di catatan rilis bersama SHA-256-nya.

## Nanti kalau rilisnya sering

- Token Marketplace biasa (PAT global) dihentikan Microsoft pada 27 Januari 2027. Kalau mau otomatis, pakai [Trusted Publishing](https://code.visualstudio.com/api/working-with-extensions/publishing-extension) lewat GitHub Actions.
- Cursor punya marketplace sendiri. Sebelum ekstensinya ada di sana, pasang dari dalam aplikasi lewat *Connect Editors…*.
