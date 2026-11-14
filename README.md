# Catail Convert

Dosyaları buluta yüklemeden, kendi bilgisayarında dönüştüren Windows aracı. Catail Studio'nun ikinci kedisi.

- %100 çevrimdışı: hiçbir dosya bir sunucuya gitmez, telemetri yok, hesap yok.
- Ücretsiz ve açık kaynak (MIT).
- Catail'in pembe kedili teması, kedileri ve pati imleçleri.

## Neleri dönüştürür

| Tür | Girdi | Çıktı |
|---|---|---|
| Görsel | PNG, JPG, WEBP, AVIF, SVG, ICO, BMP, TIFF, GIF | PNG, JPG, WEBP, AVIF, ICO (16–256 çok boyutlu), BMP, TIFF, PDF |
| Belge | MD, TXT, HTML, PDF | HTML, PDF, TXT; görselleri tek PDF'te birleştirme, PDF birleştirme, sayfa aralığıyla bölme |
| Veri | JSON, CSV, YAML, TOML, XML | JSON (düzenli/küçük), CSV, YAML, TOML, XML, Markdown tablo |
| Arşiv | ZIP, TAR.GZ, TAR, klasörler | ZIP, TAR.GZ |
| Ses ve video | MP4, MKV, MOV, WEBM, AVI, MP3, WAV, FLAC, OGG, M4A | MP4 (H.264), WEBM, GIF, MP3, WAV, FLAC, OGG |

Görsel ayarları: kalite (1–100), oranı koruyarak küçültme, EXIF/GPS silme (renk profili korunur).
Veri: CSV ayırıcı seçimi, çıktı her zaman UTF-8; Windows-1254 ve UTF-16 girdiler de okunur.

### Ses ve video: FFmpeg

FFmpeg uygulamayla gelmez. İlk ses/video dönüşümünde uygulama sorar; yalnızca **İndir ve kur**'a basılırsa
resmi statik Windows derlemesi (gyan.dev, ffmpeg.org'un bağlantı verdiği adres, ~110 MB) indirilir, SHA-256 ile
doğrulanır ve `%APPDATA%\com.catail.convert\ffmpeg\ffmpeg.exe` olarak saklanır. PATH'te zaten bir `ffmpeg.exe` varsa
hiçbir şey indirilmez. Uygulamanın internete çıktığı tek durum budur.

### Bu sürümde olmayanlar

- **PDF sayfalarını görsele çevirme:** tam bir PDF çizici gerekir (pdfium/MuPDF, C/C++). Saf Rust ile çevrimdışı
  yapılamadığı için eklenmedi.
- **HTML → PDF** yalnızca metni aktarır; sayfa düzeni ve CSS taşınmaz.
- **AVIF okuma** saf Rust'ta henüz yok; AVIF dosyalarını pencere (WebView2) çözer ve PNG olarak Rust'a verir. Yine
  cihazda, çevrimdışı.
- Markdown/TXT → PDF, Windows'un kendi yazı tiplerini kullanır (Segoe UI, Consolas); alt kümesi gömülür.

## Kullanım

- **Kedi kutusu:** tepsi simgesine tıkla ya da `Alt+C`. Dosyaları kedinin üstüne bırak, çıkan baloncuklardan biçimi seç.
- **Stüdyo penceresi:** çok dosya için; her satırda hedef biçim, boyut karşılaştırması (4,2 MB → 680 KB, −84%),
  çıktı klasörü, toplu ilerleme, "Klasörde göster" ve "ZIP olarak indir".
- **Panodan:** uygulamada `Ctrl+V`; kopyalanan dosyalar, görsel ya da metin (JSON/XML/CSV/Markdown tanınır) listeye girer.
  Sonuç tek tıkla panoya geri kopyalanır.

## Catail ile birlikte

Catail (ekran görüntüsü ve pano kuyruğu) de yüklüyse iki uygulama birbirini bulur; biri olmadan öbürü yine çalışır.

- **Catail'de:** alan seçince araç çubuğunda ve sağ tık menüsünde *Dönüştür* (görüntü Convert'in kedi kutusunda açılır);
  kuyruk panelinde *Dönüştür* (tümü ya da seçilenler Convert'in stüdyo penceresinde açılır); tepside *Catail Convert'i aç*.
- **Convert'te:** dönüştürülenler için *Kuyruğa ekle* / *Kuyruk oluştur* (satırda, altta ve kedi kutusunda); Catail'in kuyruğunda
  bir şey varsa *Kuyruktakileri dönüştür*; ayarlarda *Catail'in kedisini ve dilini kullan* ve *Dönüştürülenleri kendiliğinden
  kuyruğa ekle*.
- Köprü tamamen yereldir: `%LOCALAPPDATA%\Catail Studio\bridge\` içinde her uygulamanın küçük bir JSON'u ve açıkken
  tuttuğu bir kilit dosyası (`src-tauri/src/bridge.rs`, iki depoda aynı dosya). İşler diğer exe'ye komut satırıyla verilir:
  Catail `--enqueue`, Convert `--box` / `--studio`.

## Sürüm çıkarmak

`package.json`, `src-tauri/Cargo.toml` ve `src-tauri/tauri.conf.json` içindeki sürümü yükselt, commit et, `vX.Y.Z` etiketini
gönder. GitHub Actions (`.github/workflows/release.yml`) testleri çalıştırır, kurulum dosyasını derler ve sürümü yayımlar; sitedeki
indirme düğmeleri en yeni kurulum dosyasını kendiliğinden bulur.

## Geliştirme

Gerekenler: Node.js 20+, Rust (stable), Windows 10/11, MSVC derleyicisi, WebView2.

```powershell
npm install
npm run tauri dev        # uygulamayı geliştirme modunda açar
npm run build            # arayüzü derler (tsc + vite)
npm test                 # arayüz testleri (vitest)
cd src-tauri
cargo test               # dönüştürücü testleri
cargo clippy --all-targets -- -D warnings
```

`npm run dev` tarayıcıda da açılır; Tauri yokken komutlar `src/lib/devMocks.ts` ile örnek yanıt verir (yalnız geliştirmede).

## Yapı

```
src-tauri/src/
  lib.rs              Tauri kurulumu, komutlar, Alt+C kısayolu
  commands.rs         Pencerenin çağırdığı komutlar
  windows.rs          Stüdyo penceresi, kedi kutusu, tepsi
  models.rs           FileMetadata, ConversionJob, GlobalConversionOptions, ProgressPayload…
  converters/
    mod.rs            Biçim tanıma, yönlendirici, rayon ile paralel toplu iş
    image_conv.rs     Görseller
    doc_conv.rs       PDF, Markdown, HTML, TXT
    data_conv.rs      JSON, CSV, YAML, TOML, XML
    archive_conv.rs   ZIP, TAR.GZ
    media_conv.rs     FFmpeg: onaylı indirme ve dönüştürme
src/
  App.tsx             "main" → stüdyo, "dropzone" → kedi kutusu
  components/         CatMascot, DropzoneArea, ConversionQueue, SettingsDrawer, FfmpegPromptModal, MiniDropzone, StudioWindow
  store/              Zustand: liste ve ayarlar
  i18n/               tr.json, en.json
  assets/             Catail'den: theme.css, cat-art.css, kediler, pati imleçleri, logo
```

Komutlar ve olay:

- `analyze_files(paths) -> Vec<FileMetadata>`
- `start_batch_conversion(jobs, options) -> BatchSummary`
- `check_or_install_ffmpeg() -> bool` (indirme yalnızca kullanıcı onayından sonra çağrılır; `ffmpeg_status` ağa çıkmadan bakar)
- Olay `conversion://progress`: `{ job_id, status, progress, output_path, saved_bytes, outputs, output_bytes, error }`

Uygulama simgesi geçici (Catail'in kutudaki kedisi); Catail Convert'in harf işareti hazır olunca `npx tauri icon` ile değişir.

## Lisans

MIT. Bkz. [LICENSE](LICENSE).
