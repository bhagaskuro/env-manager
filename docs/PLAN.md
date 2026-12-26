# Rencana Environment Manager

Aplikasi desktop gratis untuk Mac, Windows, dan Linux yang mengumpulkan file `.env` dari semua project ke satu tempat terenkripsi. Semuanya berjalan lokal: tanpa server, tanpa akun, tanpa telemetry.

Lisensinya PolyForm Noncommercial 1.0.0: boleh dipakai, diubah, dan dibagikan, asal bukan untuk tujuan komersial.

## Prinsip

1. **Data tidak pernah keluar dari laptop.** Aplikasi dan ekstensi tidak membuka koneksi internet.
2. **Terkumpul sendiri.** User tidak perlu menginput env secara manual.
3. **File user tidak ditimpa diam-diam.** File ke aplikasi berjalan otomatis, aplikasi ke file selalu lewat konfirmasi.
4. **Yang sudah tersimpan tidak hilang.** `.env` terhapus atau folder hilang, datanya tetap ada di aplikasi sampai user menghapusnya sendiri.
5. **Tidak tergantung satu editor.** Alur utamanya jalan di editor apa pun, juga saat clone lewat terminal.

## Bagian-bagiannya

| Bagian | Teknologi | Tugas |
| --- | --- | --- |
| Aplikasi | Tauri 2, React, TypeScript | Tampilan, kunci sidik jari, export |
| Inti | Rust | Enkripsi, database, parser `.env`, pemantau folder, soket lokal |
| Ekstensi editor | TypeScript (VS Code API) | Project di luar folder kode, tawaran restore di dalam editor |

```
Folder kode (editor apa pun)  --(pemantau folder)------+
                                                       v
Editor + ekstensi  --(jalur lokal)---------->  Inti (Rust)  -->  SQLite terenkripsi
                                                       ^
                                                       |
                                          Aplikasi (Mac, Windows, Linux)
```

## Satu repo untuk Mac, Windows, dan Linux

Ketiganya dibangun dari repo ini. Mac dikerjakan lebih dulu, lalu Windows, lalu Linux. Mac sudah dirilis. Versi Windows sudah ditulis, tapi belum dicoba di PC sungguhan. Tampilan, enkripsi, database, parser `.env`, pemantau folder, riwayat, dan salinan production dipakai bersama. Yang berbeda hanya bagian yang menyentuh sistem:

| Kebutuhan | Mac (sudah jalan) | Windows (sudah ditulis) | Linux (rencana) |
| --- | --- | --- | --- |
| Buka kunci | Touch ID atau password Mac | Windows Hello (wajah, sidik jari, PIN), atau password Windows | Password akun, atau sidik jari kalau didukung (polkit) |
| Tempat kunci enkripsi | Keychain | Credential Manager | Secret Service (GNOME Keyring, KWallet) |
| Jalur ke ekstensi editor | Unix domain socket | Named pipe | Unix domain socket |
| Setelah jendela ditutup | Ikon di Dock | Ikon di pojok taskbar | Ikon di tray, kalau ada |
| Notifikasi | Notifikasi macOS | Notifikasi Windows | Notifikasi desktop (freedesktop.org) |
| Izin file | 0600 | Hanya akun pemiliknya (ACL) | 0600 |
| Nyala saat login | Login Items (`SMAppService`) | Startup Apps | Autostart (`.desktop`) |
| Mencari editor | `/Applications` | Daftar aplikasi terpasang di registry | `PATH` dan file `.desktop` |
| File instalasi | `.dmg` | Installer `.exe` | AppImage, `.deb`, `.rpm` |

Kode khusus sistem ada di `src-tauri/src/system/`: satu folder per sistem, dan `unix.rs` untuk yang sama di Mac dan Linux. Kata-kata dan shortcut yang berbeda di tampilan ada di `src/platform.ts`.

Yang perlu diperhatikan di Linux: sebagian komputer tidak punya Secret Service, jadi perlu cara cadangan seperti passphrase. Jumlah folder yang bisa dipantau juga dibatasi sistem (inotify), jadi folder kode yang besar perlu ditangani khusus.

## Dukungan editor

| Editor | Cara terhubung |
| --- | --- |
| Antigravity, VS Code, Cursor, dan turunan VS Code lain | Pemantau folder dan ekstensi |
| Android Studio, JetBrains, Xcode, Zed, terminal | Pemantau folder |

- **Pemantau folder** adalah jalur utama. User memilih folder tempat menyimpan kode, lalu semua project di dalamnya terkumpul otomatis.
- **Ekstensi** adalah tambahan. Satu ekstensi yang sama dipakai di semua turunan VS Code.
- Ekstensi hanya memakai API VS Code standar, dan `engines.vscode` tidak boleh lebih baru dari 1.105, versi dasar Cursor saat ini (Antigravity IDE 1.107). Sekarang dipakai `^1.90.0`.
- Paket ekstensi ikut di dalam aplikasi. Aplikasi memasangnya lewat perintah bawaan tiap editor setelah user mencentang editornya.
- Ekstensinya ada di [Open VSX](https://open-vsx.org/extension/bhagaskuro/env-manager-desktop) (dipakai Antigravity) dan [VS Code Marketplace](https://marketplace.visualstudio.com/items?itemName=bhagaskuro.env-manager-desktop). Cursor punya marketplace sendiri, dan cara masuknya belum dicek.

## Cara kerja

**Ada project baru atau `.env` berubah**
1. Pemantau folder, atau ekstensi, menemukan `.env*` dan membaca URL git remote. Folder seperti `node_modules` dilewati.
2. Token yang terselip di URL git dibuang.
3. Isi file, nama project, path folder, dan URL masuk ke aplikasi.
4. Aplikasi menyimpannya, atau menambah versi baru kalau isinya berubah.

**Repo baru di-clone**
- Env-nya sudah pernah tersimpan: muncul tawaran untuk memulihkan `.env`, di dalam editor kalau ada ekstensinya, atau lewat notifikasi macOS kalau tidak.
- Tawaran muncul sekali per folder, sampai folder itu punya `.env` lagi. Kalau folder itu sendiri belum pernah tersimpan, isinya diambil dari clone lain dengan remote yang sama.
- Restore hanya membuat file yang belum ada, dengan izin baca untuk pemiliknya saja (0600). File yang sudah ada tidak pernah ditimpa.
- Belum pernah tersimpan: project dicatat, daftar key diambil dari `.env.example`, dan masuk ke *Missing values*.
- Key yang memang opsional bisa ditandai boleh kosong, supaya project-nya tidak terus dianggap belum lengkap.

Project dikenali dari path folder. Kalau folder lamanya sudah tidak ada dan repo yang sama di-clone lagi, project baru itu mengambil alih data yang tersimpan. Dua clone dari repo yang sama tetap terpisah selama dua-duanya masih ada.

**Menyala saat login**
- Env hanya terkumpul selama aplikasinya berjalan, jadi ada tawaran untuk menyalakannya saat login. Pilihannya di tangan user, dan bisa diubah di menu *More*.
- Saat dinyalakan otomatis, jendelanya tidak muncul dan Touch ID tidak diminta.

**Import hasil export**
- Project dicocokkan lewat path folder, lalu lewat remote yang sama. Kalau tidak ada yang cocok, dicatat sebagai project baru.
- Isi yang lebih baru menggantikan yang lama, dan yang lama masuk ke riwayat. File yang masih ada di folder project tidak diganti, dan import tidak pernah menulis ke folder project.
- Setelah repo-nya di-clone di Mac baru, env hasil import ditawarkan seperti restore biasa.

**Menghapus yang sudah tidak dipakai**
- File env yang sudah tidak ada di folder, dan project yang foldernya sudah tidak ada, bisa dihapus beserta riwayatnya setelah konfirmasi. Kalau project-nya muncul lagi, env-nya terkumpul lagi.

## Keamanan

Bagian ini menjelaskan versi Mac. Versi Windows dan Linux harus memenuhi aturan yang sama dengan padanannya di tabel atas. Yang berbeda di Windows ada di bawah.

- Seluruh isi file env, termasuk nama key, dienkripsi dengan XChaCha20-Poly1305 lewat library yang sudah teruji.
- Nama project, path folder, nama file, URL repo, dan tanggal tidak dienkripsi.
- Kunci enkripsi disimpan di macOS Keychain.
- Aplikasi dibuka dengan Touch ID atau password Mac. Terkunci lagi saat jendela ditutup, layar Mac terkunci, atau 5 menit tidak dipakai.
- Kunci ini menjaga tampilan. Env tetap dikumpulkan selama terkunci, jadi kunci enkripsinya ada di memori selama aplikasi berjalan.
- Aplikasi hanya membaca folder yang dipilih user, ditambah project yang dibuka di editor yang sudah diizinkan. Folder yang dikecualikan tidak pernah dibaca.
- Ekstensi di tiap editor harus diizinkan sekali dari aplikasi. Izin itu melekat pada editor yang tersambung (dikenali oleh sistem dari prosesnya) dan token acak milik ekstensi. Ekstensi lain di editor yang sama bisa meminta hal yang sama kalau ikut diizinkan.
- Soket lokal hanya bisa diakses oleh user yang sedang login. Yang lewat hanya path folder, nama file, tanggal, dan jumlah nilai. Isi env tidak pernah lewat soket: aplikasi sendiri yang menulis file.
- Restore saat aplikasi terkunci meminta Touch ID atau password dulu.
- Clipboard dikosongkan semenit setelah nilai atau seluruh isi file di-copy, kecuali isinya sudah diganti.
- Salinan env (misalnya untuk production) hanya ada di aplikasi, terenkripsi seperti env lain. Tidak pernah ditulis ke folder project, tidak ikut ditawarkan saat restore, dan tidak tersentuh saat folder dibaca ulang. Editan yang belum disimpan juga disimpan terenkripsi, jadi tidak hilang saat aplikasi ditutup.
- Export satu file env meminta Touch ID atau password lagi, dan hasilnya teks biasa yang hanya bisa dibaca pemiliknya (0600).
- Export JSON selalu meminta Touch ID atau password lagi. Default-nya terenkripsi dengan passphrase (Argon2id dan XChaCha20-Poly1305), teks biasa harus dipilih sendiri.

### Yang berbeda di Windows

- **Kunci enkripsi** ada di Credential Manager. User lain di PC itu tidak bisa membacanya, tapi program lain yang dijalankan user yang sama bisa. Di Mac, program lain harus minta izin dulu.
- **Password Windows** hanya ditanya kalau Windows Hello tidak ada atau tidak bisa dipakai. Yang diterima cuma password milik akun yang sedang dipakai. Akun tanpa password lolos dengan password kosong, karena memang tidak ada yang bisa dicek.
- **Named pipe** hanya bisa dibuka akun itu sendiri, tidak dari komputer lain. Namanya acak dan berganti setiap aplikasi dibuka, lalu dicatat di folder data supaya ekstensi bisa menemukannya.
- **File hasil restore dan export** hanya bisa dibuka akun pemiliknya dan Windows sendiri. Di drive tanpa izin file, seperti kebanyakan USB, ini tidak bisa.
- **Import** tidak pernah membuka alamat jaringan (`\\server\…`) yang tertulis di file, karena Windows akan mencoba login ke sana.
- **WebView2** dari Microsoft menggambar jendelanya. Koneksi latar belakangnya dimatikan lewat pengaturan, dan `scripts/check-windows.mjs` mengecek bahwa aplikasinya tidak menghubungi komputer lain.
- Installer belum ditandatangani, jadi SmartScreen akan memberi peringatan saat dibuka.

**Batasannya:** `.env` di folder project tetap berupa teks biasa. Aplikasi ini merapikan dan mem-backup env, tidak melindungi file aslinya.

## Tahapan

1. **Alur inti (selesai 25 Desember 2026).** Pilih folder kode, semua env di dalamnya muncul di aplikasi. Sudah terenkripsi sejak tahap ini.
2. **Pemakaian harian (selesai 25 Desember 2026).** Touch ID, pencarian, copy, riwayat versi, export JSON, pilihan boleh kosong.
   Tambahan setelah dicoba: salin seluruh isi file, salinan env untuk production yang bisa diedit dan di-export, Touch ID yang muncul sendiri.
3. **Restore dan ekstensi (selesai 25 Desember 2026).** Tawaran restore setelah clone, ekstensi untuk Antigravity, VS Code, dan Cursor, daftar project yang dikecualikan.
   Tambahan setelah diperiksa (26 Desember 2026): nyala saat login, import hasil export, hapus file dan project lama.
4. **Rilis Mac (selesai 26 Desember 2026).** File `.dmg` di GitHub, ekstensi di Open VSX dan VS Code Marketplace. Rilisnya tanpa notarization, karena itu butuh akun Apple berbayar. Langkahnya ada di [RELEASE.md](RELEASE.md).
5. **Windows (kodenya selesai 26 Desember 2026, belum dirilis).** Bagian khusus sistem dipisah sekali supaya ketiga sistem memakai inti yang sama, lalu padanan Windows di tabel atas dibuat. Setiap perubahan di-build dan dites di tiap sistem lewat GitHub Actions.
   Sebelum dirilis, yang ini harus dicoba di PC Windows sungguhan: Windows Hello, password sebagai cadangan, terkunci saat layar terkunci, notifikasi dengan tombol Restore, ikon di taskbar, nyala saat login, dan installer-nya.
6. **Linux.** Padanan Linux di tabel atas, dicoba di beberapa distro lewat mesin virtual.

Tahap 1 dianggap selesai kalau: clone atau buat project di folder kode lewat editor apa pun, project-nya muncul di aplikasi lengkap dengan isi dan URL repo, lalu ikut berubah saat `.env` diedit.

## Belum dikerjakan

Sync cloud, fitur tim, plugin khusus JetBrains, dan perintah CLI.

## Nama

Sejak versi 0.1.1 aplikasinya bernama **Environment Manager** (sebelumnya Env Manager). Ekstensinya **Environment Manager Desktop**, karena "Environment Manager" sudah dipakai ekstensi lain di VS Code Marketplace.

Nama lama masih dipakai di dalam, dan dua ini tidak boleh diganti:

- `com.bhagaskuro.envmanager`: tempat data dan kunci enkripsi user. Kalau berubah, aplikasi tidak menemukan data yang sudah tersimpan.
- `env-manager-desktop`: ID ekstensi di Open VSX. Kalau berubah, dianggap ekstensi baru.
