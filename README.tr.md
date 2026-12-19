# Folder Explorer

[English](README.md) · **Türkçe**

<p align="center"><img src="docs/media/promo.gif" width="800" alt="Tanıtım animasyonu: simgeler birbirinin üstüne bırakılıp Games grubu oluşuyor, grup telefon klasörü gibi açılıyor, ardından özellikler ve logo görünüyor"></p>

Windows masaüstünü telefon ana ekranı gibi kullanmanı sağlar: bir simgeyi başka bir simgenin
üstüne bırakınca grup oluşur, gruplar iç içe olabilir, her şey animasyonlu ve özelleştirilebilir.

Gruplar **sanaldır**: dosyaların diskte yerinden oynamaz, gruplama yalnızca Folder Explorer'ın
kaydında tutulur. Uygulama kapanınca Windows'un kendi simgeleri geri gelir.

## İndir

[Son sürümden](https://github.com/Cafunw/folder-explorer/releases/latest) **`Folder.Explorer_<sürüm>_x64-setup.exe`**
dosyasını indirip çalıştır (yönetici izni gerekmez, yalnızca senin kullanıcına kurulur). Kurulum
İngilizce ya da Türkçe olabilir; uygulama kurulumda seçtiğin dille açılır, sonra Ayarlar'dan
(Ayarlar ▸ Görünüm ▸ Dil) değiştirebilirsin. Kurulum dosyası henüz imzasız olduğu için Windows SmartScreen uyarı verebilir:
**Ek bilgi ▸ Yine de çalıştır**. Gereken: Windows 11 (x64).

Yeni sürümleri uygulama kendisi haber verir; *Yükle*'ye basmadan hiçbir şey kurulmaz. Bunun için günde bir
kez GitHub'daki son sürümün numarasına bakar, senin hakkında hiçbir şey göndermez (kapatmak için:
Ayarlar ▸ Davranış ▸ Güncellemeleri denetle). Bunun dışında uygulama kendi başına internete bağlanmaz.

## Kullanım

| İşlem | Nasıl |
|---|---|
| Grup oluştur | Bir simgeyi başka bir simgenin ortasına sürükle-bırak |
| Gruba ekle | Simgeyi grubun üstüne bırak (üstünde beklersen grup açılır) |
| Gruptan çıkar | Açık gruptan simgeyi panelin dışına sürükle |
| Yer değiştir | Simgeyi dolu bir hücrenin kenarına bırak |
| Grubu aç | Gruba tek tıkla; Esc bir üst seviyeye döner |
| Yeniden adlandır | F2 (gerçek dosyanın adı değişir) ya da grup başlığına tıkla |
| Sil | Delete → Geri Dönüşüm Kutusu (grup silinince içindekiler dışarı çıkar), Shift+Delete → Windows sorduktan sonra kalıcı olarak siler |
| Geri al / yinele | Ctrl+Z / Ctrl+Y |
| Sayfa değiştir | Fare tekerleği, PageUp / PageDown, ok tuşlarıyla sayfa kenarını geç, ya da sürüklerken ekran kenarında bekle |
| Ok tuşları | En yakın simgeye geçer (sayfanın kenarında bir sonraki sayfaya); **Shift** + ok seçimi genişletir, Home / End ilk / son simge. Hiçbir şey seçili değilse ilk simgeyi seçer. Kutuda ↓ içine girer, ilk satırda ↑ kutuyu seçer; açık grupta grubun ızgarasında gezer |
| Simgeleri gizle / göster | Boş masaüstüne **çift tık** (Ayarlar'da "Çift tıkla gizle"); gizliyken masaüstünde herhangi bir yere çift tık geri getirir |
| Simge boyutu | **Ctrl + fare tekerleği** (Ayarlar'da "Ctrl+tekerlek ile boyut") ya da uygulama ayarları |
| Uygulamayla aç | Dosyaları bir uygulamanın (`.exe` ya da ona giden kısayol) üstüne bırak: "<Uygulama> ile aç" yazar, dosyalar yerinde kalır. **Shift** basılıyken bırakmak eskisi gibi grup yapar. Dosya Gezgini'nden sürüklenen dosyalar için de geçerli |
| Dışarıdan klasöre bırak | Dosya Gezgini'nden bir klasör simgesine (ya da klasör kısayoluna) bırakmak Windows gibi: aynı sürücüde taşır, başka sürücüde kopyalar; **Ctrl** kopyalar, **Shift** taşır. Taşıma Ctrl+Z ile geri alınır |
| Ara | Masaüstündeyken yazmaya başla |
| Hızlı önizleme | Seçili simgede **Boşluk**: resim, GIF, video, ses, PDF, metin / kod, klasör içeriği, grup; ← → önceki / sonraki, Enter açar, Boşluk / Esc kapatır |
| Komut paleti | Aramada `>` yaz ya da masaüstünde (simge seçili değilken) **Ctrl+Shift+P**: Yenile, Sırala, simge boyutu, Yeni grup, Yeni kutu / başlık / ayraç, Geri al… |
| Çoklu seçim | Ctrl+tık ya da boş alanda dikdörtgen çiz |
| Simgeleri düzenle | Sistem tepsisi menüsünde ya da komut paletinde **Simgeleri düzenle** ya da bir simgeye **uzun bas** (~0,6 sn, kıpırdatmadan). Simgeler sallanır, köşelerinde rozet çıkar: **×** dosyayı Geri Dönüşüm Kutusu'na taşır, **−** grubu dağıtır (içindekiler kalır) ya da başlığı kaldırır; hepsi Ctrl+Z / "Geri al" ile döner. Bu modda sürükleme hemen başlar, tıklamak dosya açmaz (gruplar açılır). Çıkmak için **Esc**, boş masaüstüne tık ya da üstteki **Bitti**. Düzen kilitliyken açılmaz; "Hareketi azalt" açıksa simgeler sallanmaz, yalnızca rozetler görünür |
| Kutu (Fences) | Sistem tepsisi menüsünde Yeni ▸ **Kutu** ya da komut paletinde **Yeni kutu**: masaüstünde hep açık duran bir grup (varsayılan 3×2 hücre). Simgeleri içine sürükle (gövdede yer açılır, başlığa bırakmak sona ekler), dışarı sürükleyince masaüstüne çıkar. Başlıktan sürükle = taşı (hücreye oturur, kesik çizgi nereye gideceğini gösterir), sağ alt köşeden sürükle = boyutlandır, başlığa çift tık / F2 = ad, ⌄ düğmesi = katla / aç (katlanmış kutunun hücreleri ayrılmış kalır), sağ tık = Daralt / Genişlet, Yeniden adlandır, Ayarlar…, Kutuyu dağıt, İçindekilerle birlikte sil; ayar düğmesi = grubun ayarları. Var olan bir grubu ayarlarındaki görünüm seçiminden kutuya çevirebilirsin |
| Başlık / Ayraç | Sistem tepsisi menüsünde Yeni ▸ **Başlık** (3 hücre) ya da **Ayraç** (sağdaki boş hücreler, en çok 6), ya da komut paletinde Yeni başlık / Yeni ayraç: ilk boş yere eklenir. Tık = seç, sürükle = taşı, sağ kenardaki tutamak = genişlik, çift tık / F2 / Ctrl+E = metni düzenle, Delete = sil (Ctrl+Z geri alır). Sağ tık: Düzenle, Hizala ▸ Sol / Orta, Biçim ▸ Başlık / Ayraç, Altı çizili, Sil |
| Grup türü | Grubun ayarlarında **Tür**: Normal, **Akıllı** (kurala uyan masaüstü simgelerini kendisi toplar), **Canlı klasör**, **En çok kullanılanlar**, **Geçici masa**. Sistem tepsisi menüsünde Yeni ▸ Akıllı grup / Canlı klasör / En çok kullanılanlar (ya da komut paletindeki aynı komutlar) doğrudan oluşturur. Simgenin köşesindeki küçük rozet türü gösterir |
| Akıllı grup kuralı | Koşullar: Uzantı (`png, jpg`), Ad içerir / ile başlar, Tür (Resim, Belge, Oyun…), Yaş (N günden yeni / eski); "Tümü" ya da "Herhangi biri". Altta kaç öğenin toplanacağı canlı görünür |
| Canlı klasör | Gerçek bir klasörün içeriğini gösterir (İndirilenler, Belgeler, Resimler ya da seçtiğin klasör), değişiklikleri anında izler; en yeni 500 öğe. Çift tık açar, Boşluk önizler, sağ tık Windows'un klasik menüsü, F2 / Delete çalışır. Dışarı sürüklemek dosyayı taşır; gruba bırakılan dosyalar o klasöre taşınır. Bu öğeler masaüstü düzenine girmez |
| En çok kullanılanlar | En sık açtığın simgeleri (4–30 adet) kendisi listeler; içine bırakılamaz, içinden sürüklenemez |
| Geçici masa | İçine giren öğelerin ne zaman girdiği tutulur; N günden (1–90) eski olanlar için başlıkta uyarı ve **Arşive taşı** düğmesi (yanındaki "Arşiv" grubuna taşır, yoksa oluşturur; Ctrl+Z geri alır). Simgede eski öğe sayısı görünür |
| Gösterim | **Panel** (varsayılan), **Yığın** (en çok 9 öğe simgeden yelpaze gibi açılır, fazlası simgenin üstünde ızgara balonu; Esc ya da dışarı tık kapatır), **Sekmeli** (alt gruplar sekme olur, gruptaki gevşek öğeler "Genel" sekmesinde; sekme başlığına bırakmak o gruba ekler, "+" yeni sekme, çift tık ad), **Kutu** |
| Kilit | Grubun ayarlarında **Kilit**: PIN (4–12 hane) belirle; Windows Hello varsa açarken önce o sorulur, PIN yedek kalır. Kilitli grubun simgesinde kilit görünür, içeriği aramada çıkmaz; açıldıktan sonra kapatınca 5 dakika açık kalır, uygulama yeniden başlayınca yine kilitlenir. Kilit yalnızca bu uygulamada içeriği gizler — dosyalar Dosya Gezgini'nde görünür |

**Arama kaynakları** (Ayarlar → Arama'dan tek tek kapatılabilir): masaüstü simgeleri ve gruplar,
Başlat uygulamaları, hesap makinesi (`2+3*4`, `sqrt 2`, `200+10%`; Enter sonucu kopyalar), Windows
Ayarlar sayfaları (ör. "bluetooth", "gece ışığı"), son kullanılan dosyalar, Windows Search dizinindeki
dosyalar (en az 3 harf) ve en altta "Web'de ara" (Google, varsayılan tarayıcıda).

**Temel kural: Windows'a dokunmuyoruz.** Uygulama kayıt defterini değiştirmez, Explorer'a müdahale
etmez, sistem menülerine kanca takmaz. Tek müdahale, kendi simgelerimizi gösterirken Windows'un
simge listesini gizlemektir; uygulama kapanınca (ya da çökünce) Windows'un simgeleri geri gelir.
Tek istisna senin seçimin: Windows'un Yeni ▸ menüsündeki **Yeni grup oluştur** girişi (yalnızca
bu kullanıcı için standart bir kayıt; Ayarlar ▸ Davranış'tan kapatınca ya da kaldırınca silinir).

**Sağ tıkta Windows'un kendi menüsü açılır.** Boş masaüstünde menüyü doğrudan Explorer açar;
Windows 11'in varsayılan menüsü ve Yeni alt menüsü kullanılır. Masaüstü dosya, klasör, kısayol ve sistem simgelerinde de Windows 11'in varsayılan menüsü açılır; klasik menü **Daha fazla seçenek göster** içindedir.
Uygulama kendi menü pencerelerini oluşturmaz. Yeniden adlandır ve Sil, Ctrl+Z desteği için mevcut
uygulama işlemlerine bağlıdır. Shift+F10 / menü tuşu da aynı yerel menüleri açar.
Windows masaüstü menüsündeki Görünüm/Sıralama komutları Explorer simgelerine aittir;
uygulamanın simge boyutu ve düzeni uygulama ayarları, Ctrl+tekerlek ve komut paletinden yönetilir.
Akıllı grup, canlı klasör, kutu, başlık ve ayraç oluşturma komutları sistem tepsisi menüsünün Yeni alt menüsünde ve komut paletinde bulunur.

Gruba ya da kutuya sağ tıklamak küçük bir menü açar: Aç (kutuda Daralt / Genişlet),
Yeniden adlandır, Ayarlar… (ad, renk, görünüm… penceresi), Grubu dağıt (kutuda Kutuyu dağıt), İçindekilerle birlikte sil.
Seçili simge için Ctrl+E de ayar penceresini açar (dosyalar için özel ad ve simge).

Yeni grup için: masaüstü menüsünde Yeni ▸ Yeni grup oluştur, sistem tepsisi menüsünde Yeni ▸ Grup,
**Ctrl+Shift+N**, bir simgeyi başka bir simgenin üstüne bırakmak, ya da Dosya Gezgini'nde sağ tık ▸
Yeni ▸ **Yeni grup oluştur** (masaüstü öne gelir, boş grup açılır ve adlandırılır). Yeni ▸ ile oluşturduğun öğe
sağ tıkladığın yerde belirir ve hemen adlandırılır.

Her grup ayrı ayrı düzenlenebilir (sağ tık → Ayarlar… ya da açık grubun başlığındaki
düğme): ad, renk, arka plan opaklığı (%0 = tamamen saydam), bulanıklık, köşe, 2×2 / 3×3 önizleme,
özel resim, açılış stili (iOS / Android), açılış animasyonu ve panel opaklığı. Ayarlanmayanlar genel
ayarları izler.

Ayarlar penceresinin bölümleri (çoğunda canlı önizleme var):

* **Görünüm:** dil (English / Türkçe), tema, vurgu rengi, seçim rengi / stili (dolgu, çerçeve, ışıma) ve seçim dikdörtgeni
  köşesi, sayfa göstergesi (nokta, çizgi, sayı, gizli; alt, üst, sol, sağ).
* **Temalar:** hazır temalar (Varsayılan, Cam, Neon, Minimal, macOS, Gece) ve tema dosyasını dışa /
  içe aktarma. Tema yalnızca görünümü değiştirir; düzen, kısayollar ve davranış ayarları kalır.
* **Duvar kağıdı:** Windows / resim / renk / gradyan, bulanıklık, karartma; vurgu rengini duvar
  kağıdından alma; gece ayrı duvar kağıdı (gündüz ve gece başlangıç saatleri); bir ekranın belirli
  bir sayfasına özel duvar kağıdı.
* **Simgeler ve ızgara:** simge plakası (yok, daire, yumuşak kare, kare, damla; renk, opaklık, iç
  boşluk), simge paketi (PNG / ICO / SVG dosyaları olan bir klasör: dosya adı uygulamanın adıyla
  eşleşen simgeler değişir, ör. `chrome.png`), simge ölçeği (Ctrl+fare tekerleği ile de), ızgara.
* **Etiketler:** yazı tipi, boyut, kalınlık, renk, gölge, yalnızca üzerine gelince göster.
* **Gruplar:** grup stili ve grup çerçevesi (kenarlık, gölge, gradyan, iç ışıma).
* **Saydamlık**, **Animasyon** (hız, açılış stili, sayfa geçişi, fare üstü efekti, derinlik efekti, yay
  sertliği / esneklik, sesler ve ses düzeyi), **Davranış** (çift tıkla gizle, Ctrl+tekerlek,
  Boşluk ile hızlı önizleme, dosyayı uygulamaya bırakınca o uygulamayla aç, Windows'un Yeni
  menüsünde "Yeni grup oluştur"), **Arama** (yazınca ara;
  hesap makinesi, son kullanılan dosyalar, dosyalar, Windows ayarları, web'de ara), **Performans**
  (düşük RAM modu, oyun modu, pil modu), **Yedekleme**.

**Duvar kağıdı ve görünüm ayrıntıları:** Bir sayfanın kendi duvar kağıdı varsa o gösterilir, yoksa
gece saatlerinde gece duvar kağıdı, yoksa ana duvar kağıdı; sayfa değişince yumuşakça geçer. Gündüz /
gece geçişi tam o saatte olur (uygulama arada hiçbir şeyi yoklamaz). Derinlik efekti ve bulanıklık yalnızca
uygulamanın kendi çizdiği duvar kağıtlarında (resim, renk, gradyan) çalışır; "Windows" seçiliyken
gerçek duvar kağıdı olduğu gibi görünür. "Vurgu rengini duvar kağıdından al" birincil ekranın o anki
duvar kağıdının baskın rengini kullanır (Windows duvar kağıdı dahil); seçtiğin vurgu rengi silinmez,
seçenek kapanınca geri gelir. Simge paketinde bir simge önce öğenin adıyla, sonra dosya adıyla, kısayollarda
da hedef programın adıyla eşleşir (`chrome.png`, `google-chrome.svg`, `Google Chrome.ico` aynı sayılır);
özel simge her zaman önce gelir. Etiket yazısı büyüdükçe hücreler de büyür; "yalnızca üzerine gelince"
etiketler seçili simgelerde de görünür. Sayı biçimli sayfa göstergesinde üzerine gelince ‹ › okları çıkar.

**Animasyon ayrıntıları:** Açılış stili grubun nasıl açılıp kapandığıdır: **Yakınlaşma** (simgeden büyür),
**Yay** (aynısı, daha esnek), **3B çevirme** (simgeden dönerek gelir), **Bulanıktan** (bulanık ve küçükten
netleşir), **Solma**; bir grubun ayarlarındaki "Açılış animasyonu" genel seçimi o grup için değiştirir,
yığın yelpazesi de aynı stili kullanır. Sayfa geçişi: **Kaydırma**, **Küp** (iki sayfa bir küpün yüzleri gibi
döner), **Kart destesi** (eski sayfa geriye çekilip solarken yenisi üstüne kayar), **Solma**; tekerlek, ← →,
sayfa noktaları ve sürüklerken kenarda beklemek hepsiyle çalışır, her ekranın kendi sayfaları var. Derinlik efekti
her geçişte sayfayla birlikte hareket eder. Fare üstü efektleri: Kalkma, Büyüme, 3B eğilme (imlece doğru),
Parlama, Zıplama, Büyüteç (Dock gibi: üstündeki simge ve aynı satırdaki komşuları büyür). Sürüklerken,
ad değiştirirken ve simgeleri düzenlerken efekt olmaz. Sesler (varsayılan kapalı) uygulamanın kendi
ürettiği kısa seslerdir (dosya yok): grup açma / kapama, bırakma / birleştirme, silme, sayfa değişimi,
düzenleme modu, hata; bir süre ses çalınmazsa ses aygıtı bırakılır. "Hareketi azalt" açıkken her şey
anında olur; Windows'un animasyon ayarı kapalıyken ve oyun / pil modunda geçişler anında ya da yalnızca
solarak olur, fare üstü efektleri ve (oyun modunda) sesler kapanır.

**Oyun modu ve pil modu (Performans):** Bir uygulama ekranı tamamen kapladığında (tam ekran oyun,
kenarlıksız tam ekran pencere, F11 ile tam ekran tarayıcı ya da video) o ekran "kapalı" sayılır:
masaüstü animasyonları ve efektleri kapanır, arka plan işleri bekler. Bütün ekranlar kapalıysa
masaüstü birkaç saniye sonra tamamen uyur (neredeyse sıfır işlemci); masaüstüne dönünce (Win+D,
Alt+Tab) uyanır, simgeler bir an sonra görünür. Birden çok ekranda yalnızca oyunun olduğu ekran
kapalı sayılır. Pil modu "Otomatik"te dizüstü bilgisayar pille çalışırken ya da pil tasarrufu açıkken
efektler azalır; "Her zaman" ve "Kapalı" seçenekleri de var. Uygulama boştayken hiçbir şeyi
yoklamaz; kullanılmayan arama penceresi gizliyken belleği geri verir ve her
pencere yalnızca kendi kodunu yükler. Windows'ta "Animasyon efektleri" kapalıysa masaüstü de
animasyonsuz çalışır. Windows'un kendi duvar kağıdı kullanılırken grup arka planlarındaki bulanıklık
(altında bulanacak bir şey olmadığından) hiç hesaplanmaz.

Sistem tepsisi menüsünde Yeni ▸ (grup, akıllı grup, canlı klasör, en çok kullanılanlar, kutu, başlık, ayraç), simgeleri düzenle, uygulama ekle, ayarlar ve düzeni kilitle bulunur.

Düzen `%APPDATA%\Folder Explorer\state.json` dosyasına anında kaydedilir; son 10 sürüm
`backups\` klasöründe tutulur.

## Geliştirme

Gerekenler: Node.js, Rust (MSVC), WebView2 (Windows 11'de hazır gelir). İlk kez: `npm install`.

**Canlı çalıştırma (kurulum gerekmez):** `npm run tauri dev`. Önce çalışan Folder Explorer'ı kapat
(tepsi ▸ Çıkış); yoksa ikinci kopya açılışı ona devreder. Arayüz kodunu (`src/`) değiştirince uygulama
anında yenilenir; Rust kodunu (`src-tauri/`) değiştirince kendiliğinden yeniden derlenip açılır
(yaklaşık 20 sn). Gerçek ayarların ve grupların kullanılır. Kapatmak için terminalde Ctrl+C.

Diğer komutlar:

```bash
npm test
```

```bash
npm run lint
```

```bash
npm run tauri build
```

Son komut kurulum dosyasını üretir (`src-tauri/target/release/bundle/nsis/`); canlı çalıştırma için gerekmez.

**Sürüm:** numara yalnızca `package.json`'da tutulur; son sürümden beri değişenler
[CHANGELOG.md](CHANGELOG.md)'de `[Unreleased]` altına yazılır. Yeni sürüm tek komut:
`npm version patch -m "Release %s"` (ya da `minor` / `0.4.0`). Rust tarafını ve CHANGELOG'u günceller,
"Release X.Y.Z" commit'ini ve `vX.Y.Z` etiketini atar; `git push --follow-tags` sonrası GitHub kurulumu
etiketten derleyip sürümü notlarıyla yayınlar. Ayarlar ▸ Hakkında, yayınlanmış sürümle birebir aynı
olmayan derlemelerde "0.3.0+5 · commit · yayınlanmamış derleme" yazar; `npm run tauri dev` ile açılan
sürümde "geliştirme sürümü" yazar.

**Otomatik kontrol:** GitHub'a her push'ta testler, tip denetimi, oxlint, derleme, Rust testleri ve clippy
çalışır (`.github/workflows/ci.yml`).

* `src/` — React + Motion arayüzü, yerleşim mantığı (`src/layout/model.ts`, birim testli).
* `src-tauri/` — Rust: masaüstü katmanı, Windows simgeleri, kabuk menüleri, dosya işlemleri, kayıt.
* Ayrıntılar: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Lisans

[MIT](LICENSE). Hata bildirimi ve önerilere açık: GitHub'da bir issue aç.
