# Mistle · 3D kedi

## Mac uygulaması

3D varlıkları içeren Mac paketinde Mistle Home içindeki **Objects → Cat** anahtarını açtığında 3D kedi varsayılan olarak etkinleşir. Daha önce 3D görünümü kapatmış kullanıcılar 2D kedide kalır. **Coat** altındaki **3D Cat** anahtarını kapatarak her zaman 2D kediye dönebilirsin. 3D varlıklar eksik veya bozuksa uygulama 2D kediye geri döner. Küçük bir kartopunu kediye doğru yuvarla. Kedi topa pati atabilir veya sıçrayıp topu yakalayabilir. Hızlı atışlar kediyi irkiltebilir. **Hareketi Azalt** açıkken kedi sıçramaz.

Onaylı 25 ana durum aynen korunur ve dört kürkte de (sarman, gri, siyah, beyaz) kullanılır. 3D masaüstü kedisinde bunlara ek olarak otururken dört doğal yaşam hareketi bulunur. Yüz yıkama (`Wash`) 7,6 saniye, kulak kaşıma (`Scratch`) 4,4 saniye, tüy düzeltme (`Preen`) 4,8 saniye ve çevreyi izleme (`Watch`) 5,2 saniye sürer. Her kürk için `MCAT3D11` biçiminde 93 hareket dizisi ve 6.362 kare üretilir. Her kare görüntüye ek olarak kar maskesini, temas noktalarını ve tıklanabilir bölgeleri taşır. Topun konumunu masaüstü fiziği belirler. Sarılma sırasında üçüncü katman topun önünde kalan patileri çizer.

3D masaüstü kedisinde **Hareketi Azalt** kapalıyken yerel saat ve son etkileşimler dinlenme sürelerini ve hareket eğilimlerini yönlendirir. Gece (22.00–05.59) uykular uzar, oturma ve kıvrılma beklemeleri kısalır, kalkma, dolaşma ve sıçrama olasılığı düşer. Sabah (06.00–09.59) ve akşamüstü (17.00–21.59) daha hareketlidir. Okşama ve uyku ya da kıvrılma kediyi sakinleştirip tüy bakımına (`Wash`, `Preen`) yönlendirirken kartopu oyunu, yürüyüş, iniş ve yeniden harekete geçme canlılığı artırır. İrkilme geçici temkinlilik getirir ve çevreyi izlemeyi (`Watch`) öne çıkarır. Ruh hâli yalnızca etkin süre ilerledikçe sönümlenir ve duraklatmada sıfırlanmaz.

Kedi otururken ve bilgisayar en az 25 saniyedir kullanılmıyorken bu hareketleri görebilirsin. **Hareketi Azalt** kapalı olmalı. Oturuşta yeterli zaman varsa ilk hareket için 4–8 saniye, sonraki hareketler için 10–17 saniye bekler. Başka bir tepki araya girerse bu süre uzayabilir. Oturuş uzadıkça tüy bakımı daha olası hâle gelir. Tıklama, okşama, kucağa alma ve yaklaşan kartopu hareketi kesebilir. Kedi önce patisini toplar. Biriken karı silkelemek içinse hareketin bitmesini bekler.

Kedi aynı uzun hareketi art arda yapmaz. Örneğin yüzünü yıkayıp kulağını kaşıdıysa hemen tekrar yüzünü yıkama olasılığı düşer. Yüz yıkama bittikten ya da yarıda kesildikten sonra geçen 90 saniye boyunca bu etki giderek azalır. Mistle duraklatıldığında süre ilerlemez. Oturuşta kalan zamana yalnızca bir hareket sığıyorsa kedi yine onu seçebilir.

Bilgisayarı kullanırken kedi yeni bir gezintiye çıkmaz, kendiliğinden uyanmaz, tüy bakımı yapmaz ve kar tanesi yakalamaz. Okşamaya, kucağa alınmaya ve kullanıcının attığı kartopuna yanıt verir. **Hareketi Azalt** açıkken dört oturma hareketi, kar tanesi yakalama, saat ve ruh hâli etkileri devre dışı kalır. Kedi sıçramaz ve karı silkelenmeden temizler.

**İmleçle selamlaşma.** Kedi sakince otururken imleci uzaktan getirip başının sağında veya solunda yaklaşık yarım saniye durdur. Gözleri ve başı o yana döner. İmleci yüzüne yakın tutarsan yavaşça göz kırpar. Patilerini altına toplamışken de göz kırpar. İmleci aynı yerde bıraktığında tepkiyi tekrarlamaz. Yeniden denemek için imleci uzaklaştırıp birkaç saniye sonra geri getir. Bu etkileşim yalnızca 3D kedide, **Hareketi Azalt** kapalıyken çalışır.

Masaüstünde yürüyen kediyi kaldırdığında adımını toplar ve patilerini gevşetir. Kaldırmanın ortasında bırakırsan o anki pozdan inişe geçer. Ön patileri yere ulaşınca arka patileri de basar ve omuzları esner. Alçaktan bırakınca daha az çöker. Gövdesini ekranın alt kenarından veya Dock’tan biraz kaldırıp sabit tutarsan açılan patileri yüzeyde kalır.

Altı bırakma senaryosunu Mac’te sınamak için depo kökünde `cargo test --locked -p platform-mac --lib desktop::drops -- --test-threads=1` çalıştır. Her kayıt için yeni bir dosya yolu ver. Metal çıktıları 640 × 360 piksel, saniyede 30 kare, satır sırası yukarıdan aşağıya, alfa ile önceden çarpılmış Display P3 BGRA8 biçimindedir.

| Ortam değişkeni | Kayıt | Kare |
|---|---|---:|
| `MISTLE_DROP_BGRA` | Siyah yüksekten, sarman yarım tutuşta, gri alçaktan, beyaz Hareketi Azalt açıkken | 386 |
| `MISTLE_WALK_DROP_BGRA` | Yürüyen siyah kedi, kaldırma, iniş ve yeniden adım atma | 132 |
| `MISTLE_LOW_DROP_BGRA` | Yerden 2 pt yukarıda tutulan sarman | 112 |

Kedi otururken bir yöne önce gözlerini, ardından başını çevirir. Yavaşça göz kırparken kulaklarını gevşetir. Patilerini altına topladığında göz kırpmasıyla iç çekişi ayrı hareketlerdir. Uyurken okşarsan başını kaldırmadan iç çeker. Kucaktayken göz kırpmak için salınımı kesmez. Pusuda beklerken kuyruğunun yalnızca ucu kıpırdar.

Kedi otururken üzerine kar yağıyorsa bazen bir taneyi gözleriyle izleyip patisinde yakalar. Bilgisayarın en az 25 saniye boşta kalması, kedinin en az 3,25 saniyedir oturuyor olması ve oturma süresinin en az 8,55 saniye daha sürmesi gerekir. Tane üç saniyede erir ve damla patinin tüylerine karışır. İki deneme arasında en az 90 saniye vardır. Aynı oturuşta kar yakalama ile diğer dört uzun hareket arasında en az 10 saniye dinlenir. Oyun, kucağa alma ve okşama önceliklidir. **Hareketi Azalt** açıkken bu hareket başlamaz.

Otururken yüz yıkama, kaşıma, tüy bakımı veya izlemeyi kesersen kedi dokunuşa hemen tepki verir. Oturuşunu koruyorsa yeni bir harekete kendiliğinden başlamadan önce toparlanması için en az 650 ms ayrılır. Kar yakalamak için en az 4 saniye bekler.

Masaüstünde kedi kartopunu 6,44 saniye boyunca tutar. Yanına yatarken topu önce yerde yuvarlar, sonra göğsüne çeker. Doğrulurken bir ön patisiyle kara dayanır, diğeriyle topu indirip ileri yuvarlar. İkinci pati de yere basınca ağırlığını ona aktarır. Top, kedinin son itişinde patinin hızıyla havalanır. `tests/desktop-contact.mjs` ara karelerde de boyun uzunluğunu, başın omuzlara uzaklığını, yüzle top arasındaki mesafeyi, patilerin kaymadan yere basmasını, topun yönünü ve bırakma hızını denetler.

Kareleri ayrı bir klasörde üretmek için `prototypes/mistle-3d` içinde `npm run build:desktop -- <hedef>` çalıştır. `MISTLE_BASE10=<eski-klasör>` ile mevcut `MCAT3D10` paketlerindeki 85 dizinin 4.705 karesini sıkıştırılmış verileriyle koruyup yalnızca sekiz yeni diziyi üretirsin. `MISTLE_COAT=ginger` ile yalnızca sarmanı üretebilirsin. Eski `MISTLE_BASE09` yolu da desteklenir. `MISTLE_CAT_CAPTURES=<hedef> MISTLE_BASE10=<eski-klasör> npm run test:desktop` komutu dört kürkteki geçişleri, temasları, tıklama alanlarını ve eski verilerin bayt bayt eşleştiğini doğrular.

Mac ortamında depo kökünden `cargo test --locked -p platform-mac --lib render::visitor_pass::cat::desktop` ile tüm masaüstü Metal testlerini, `cargo test --locked -p platform-mac --lib production_snowball` ile kartopu çizimini sınayabilirsin. `MISTLE_PLAY_SHOT` ile `pounce-hug`, `bat`, `quiet-bat` veya `startled` seçilebilir. `MISTLE_PLAY_BGRA` yeni bir dosya yoluna ayarlandığında test 640 × 360 piksel, saniyede 30 kare, ön çarpımlı Display P3 BGRA kaydı yazar. Paketlenmiş kürkleri sınamak için `MISTLE_CAT_CAPTURES` değişkenini uygulamanın `Contents/Resources/Cat3D` dizinine ayarla. 3D varsayılanını, 2D tercihinin korunmasını ve eksik ya da bozuk varlıklarda geri dönüşü sınamak için `cargo test --locked -p platform-mac --lib cat_3d_defaults_on_when_available_and_enabled_while_preserving_opt_out` ve `cargo test --locked -p platform-mac --lib missing_or_corrupt_3d_assets_fall_back_cleanly_to_2d` çalıştırabilirsin. Paketli Mac uygulamasını gerçek masaüstü oturumunda geçici profille sınamak için `scripts/test-bundle-events.sh <yol>/Mistle.app` kullanılır.

Dönüşü incelemek için depo kökünde `cargo test --locked -p platform-mac --lib scheduled_turns -- --nocapture` çalıştır. `MISTLE_TURN_BGRA` değişkenine yeni bir dosya yolu verirsen test, siyah kedinin ayakta dönüşünü, yürüyüşünü, oturarak yön değiştirmesini ve öne bakışını aynı biçimde 372 kareye kaydeder. `tests/desktop-turn.mjs` dörtte bir kare aralıklarıyla iskeleti ve pati temaslarını, `tests/desktop-pack.mjs` ise paketlenmiş görüntülerde yön değişimi sırasındaki ışık ve silüet farklarını denetler.

Kedi adım atarken okşandığında önce havadaki patisini yere koyar, sonra oturur. Dört farklı anda başlayan okşamayı kaydetmek için `MISTLE_STEP_BGRA` değişkenine yeni bir dosya yolu verip `cargo test --locked -p platform-mac --lib interrupt_a_stride -- --nocapture` çalıştır. Her sahne 90 kare sürer ve okşama sıfırdan sayınca 24. karede başlar.

Kar tanesi için `cargo test --locked -p platform-mac --lib scheduled_snowflake` komutunu kullan. `MISTLE_FLAKE_BGRA` değişkenine yeni bir dosya yolu, `MISTLE_FLAKE_COAT` değişkenine `ginger`, `grey`, `white` veya `black` vererek aynı biçimde kayıt alabilirsin.

Küçük tepkileri aynı biçimde kaydetmek için `MISTLE_REACTIONS_BGRA` değişkenine yeni bir dosya yolu verip `cargo test --locked -p platform-mac --lib held_reactions -- --nocapture` çalıştır. Bu test bekleme sürelerini kısaltır. Sarman, gri, beyaz ve siyah için sekizer saniye kaydeder ve kullandığı kare numaralarını yazar.

Kedi kıvrılırken kameraya yakın arka pati yere basar. Bilek bu patinin çevresinde döner, diğer arka bacak gövdenin altına katlanır. `node tests/desktop-visibility.mjs` oturuştan uyanışa kadar aynı kareleri kuyruk açık ve gizli olarak çizer. Böylece kuyruğun örttüğü alanla gövdenin içinde kaybolan patiyi ayırt eder.

Depo kökünde `cargo test --locked -p platform-mac --lib black_coat_folds -- --nocapture` siyah kedinin yatış ve kalkışını saniyede 15, 30 ve 60 karede ve Hareketi Azalt açıkken sınar. `MISTLE_TUCK_BGRA` değişkenine yeni bir dosya yolu verdiğinde 640 × 360 piksel, saniyede 30 karelik BGRA kaydı alır. Yalnızca pozlar arasındaki beklemeler kısaltılır.

### Doğal hareketleri sınama ve kaydetme

Mac’te depo kökünden çalıştır. İki kayıt için yaklaşık 1 GB boş alan gerekir.

```sh
kayit=$(mktemp -d)
MISTLE_LIFE_COAT=black MISTLE_LIFE_BGRA="$kayit/bakim.bgra" \
MISTLE_INTERRUPTS_BGRA="$kayit/gecisler.bgra" \
  cargo test --locked -p platform-mac --lib desktop::life:: -- --nocapture
cargo test --locked --release -p effects-render --lib desktop_day_and_interruptions -- --ignored --nocapture
```

- **Kayıtlar** 640 × 360 piksel, saniyede 30 kare, yukarıdan aşağıya sıralı, alfa ile önceden çarpılmış Display P3 BGRA8 biçimindedir. Her kayıt yeni bir dosya yolu ister. Rust testleri varsayılan olarak `assets/art/cat-3d` dizinini okur. Paket içindeki veriyi sınamak için önce `MISTLE_CAT_CAPTURES` değişkenini uygulamanın `Contents/Resources/Cat3D` dizinine ayarlayıp dışa aktar.
- **Dört hareketin** iki ucunda da nötr oturuş vardır. Yüz yıkama 229, kulak kaşıma 133, tüy bakımı 145 ve çevreyi izleme 157 kare sürer. Toplam 664 kareden her hareketin son karesini çıkarınca kesintisiz 660 kare (22 sn) kalır. `MISTLE_LIFE_COAT` için `ginger` (varsayılan), `grey`, `black` veya `white` seçebilirsin. `MISTLE_LIFE_BGRA` belirtilmezse Metal testi dört kürkü de denetler.
- **Kesinti kaydı** siyah kedinin her hareketini sırayla dokunma, okşama ve kucağa almayla keser. Her biri 40 karelik 12 dizi vardır. Olay sıfırdan sayılan 9. karede başlar. Test ilk tepki karesini, pati temaslarını ve son pozu denetler.
- **24 saatlik simülasyon** siyah kedinin karelerini çözer. Zamanlayıcıyı 15, 30 ve 60 Hz’de çalıştırır, olayları ve dakikalık kontrol noktalarını karşılaştırır. Gün akışı ve kurgulanmış kesintiler birlikte 25 durumu ve 85 diziyi kapsar. Simülasyon konum sıçramalarını, takılmaları ve zemin temaslarını denetler.
- **İskelet ve arşiv kontrollerini** bu klasörde `npm run test:desktop` ile çalıştır. `node tests/life.mjs` dört hareketi çeyrek kare adımlarıyla sınar. Dört yalama boyunca başın açısal hızını ölçer. Dil uzadığında her görüntü karesinde dil ucunun o andaki kürk yüzeyine uzaklığını denetler. `node tests/desktop-pack.mjs` her kürkteki 6.362 kareyi bağımsız olarak çözüp tıklanabilir bölgeleri, pati temaslarını, yüz yıkama ve kulak kaşıma ritmini ve oturuşa bağlanan kareleri denetler.

### Toplu çekimde kontrol noktaları

| Başlangıç | Hareket | Görüntüde aranacak ayrıntı |
|---|---|---|
| 0,00 sn | Yüz yıkama | Kedi aynı ön patisini üç kez yalar ve iki kez şakağından yanağına indirir. |
| 7,60 sn | Kulak kaşıma | Yakındaki arka pati bir kez kalkar, kulağı beş kez kaşır ve yavaşlayarak yere iner. Diğer üç pati yerinde kalır. |
| 12,00 sn | Tüy bakımı | Baş omza döner. Kedi dört kez tüylerini yalar ve her seferinde dilini geri çeker. |
| 16,80 sn | Meraklı bakış | Önce kulak yönelir. Gözler, baş ve göğüs sırayla aynı hareketi izler. Kedi gözlerini yavaşça kapatıp yeniden açar. |

Bu sıra 22 saniyelik toplu çekim içindir. Masaüstünde kedi hareketleri oturuşta kalan süreye, günün saatine ve son etkileşimlere göre seçer.

### İki kedinin gerçek zamanlı kaydı

Mac’te depo kökünden şu testi çalıştırarak iki bağımsız kedinin 56 saniyelik akışını kaydedebilirsin. Yaklaşık 1,2 GB boş alan gerekir.

```sh
kayit=$(mktemp -d)
MISTLE_FLOW_DIR="$kayit" cargo test --locked -p platform-mac --lib \
  natural_desktop_flow_film -- --ignored --nocapture
```

Test her kediyi kendi zamanlayıcısıyla oynatır. Sarman kendi hâlinde kalır. Siyah kedi yüzünü yıkarken test okşama girdisi gönderir. Hareketleri ve olay zamanlarını `timeline.txt` dosyasından izleyebilirsin. İki ham kayıt da 360 × 240 piksel, saniyede 30 kare ve ön çarpımlı Display P3 BGRA8 biçimindedir. Kaydın boyutları ve başlangıç değerleri `meta.env` dosyasında yer alır.

## Yumak

[Bahçede dene](out/Mistle-Yumak.html) · [14 saniyelik filmi izle](out/Yumak.mp4)

**Bahçe** sekmesinde Mistle otururken **Kıvrıl** düğmesine veya **M** tuşuna bas. Mistle patilerini toplar, kuyruğunu burnuna doğru kıvırır ve yanağını ön patisine dayar. Uyurken onu okşayabilirsin. **Uyan** düğmesine ya da tekrar **M** tuşuna basana kadar uyur. **Uyut** ve **U** önceki yatış hareketini başlatır.

**Yumak** sekmesinde tam döngüyü dört kürkte izleyebilirsin. Sürükleyerek açıyı değiştir, çift tıklayarak ilk açıya dön. Sağ ve sol oklarla birer kare ilerle veya geri git. Rüyadaki kulak ve pati hareketini yakından görmek için 6,5 saniye civarında çeyrek hıza geç.

Sırtın kalçaya bağlandığı yeri görmek için 6. saniyede duraklatıp Mistle’ı arkadan görene kadar sürükle. Kuyruğun çıkışını ve iki yandaki çizgileri bu açıdan izleyebilirsin.

Bu bağımsız 3D sürüm, WebGL 2 destekli bir tarayıcıda çevrimdışı çalışır. [Üretim ve kontrol notları](../../docs/tasarim/13-kedi/3d-kis.md)

## Sarılma

[Bahçede oyna](out/Mistle-Sarilma.html) · [12,4 saniyelik filmi izle](out/Sarilma.mp4)

**Bahçe** sekmesinde Mistle otururken **Sarıl** düğmesine ya da **H** tuşuna bas. Mistle kartopunu yakalayıp yanına yatar, sırtüstü dönüp topu göğsüne çeker. Arka patileriyle üç küçük tekme atar. Sonra doğrulur, topu kara indirir ve sana geri vurur.

Üstteki **Sarılma** sekmesinde modeli sürükleyerek döndürebilir, sağ ve sol oklarla kare kare gezebilirsin. **P** ile Pusu, **T** ile Yuvarla oyunu açılır. Bu iki kısayol **Bahçe** sekmesinde çalışır. **Hareketi Azalt** açıkken bahçede **Sarıl** devre dışı kalır ve **P** topu yavaşça geri iter.

Dört kürkü de içeren bu sürüm WebGL 2 ile çevrimdışı çalışır. Masaüstündeki 2D kedi ve önceki sürümler ayrı kalır. [Üretim ve kontrol notları](../../docs/tasarim/13-kedi/3d-kis.md)

## Pusu

[Bahçede oyna](out/Mistle-Pusu.html) · [10 saniyelik filmi izle](out/Pusu.mp4)

Mistle otururken **P** tuşuna ya da alttaki **Pusu** düğmesine bas. Kartopunu yerden ona doğru yavaşça yuvarlayarak da oyunu başlatabilirsin. Mistle çömelir, arka patileri arasında ağırlığını değiştirir ve topa atılır. Önce topu kucaklar, sonra patisiyle sana geri gönderir.

**T** ve **Yuvarla** önceki kartopu oyununu başlatır. **Hareketi Azalt** açıkken **Pusu** düğmesi **İt** olur. Mistle oturduğu yerden topu geri iter.

Üstteki **Pusu** sekmesinde modeli sürükleyerek sahneye farklı açılardan bakabilir, ok tuşlarıyla kare kare ilerleyebilirsin. 8,4 saniyelik hareketin filminde sıçrayış ve vuruş yavaşlatıldı. Bu sürüm dört kürkü ve **Uyanış** dâhil önceki hareketleri içerir. WebGL 2 ile çevrimdışı çalışır.

## Uyanış

[Etkileşimli sürümü aç](out/Mistle-Uyanis.html) · [16,8 saniyelik filmi izle](out/Uyanis.mp4)

**Bahçe** sekmesinde Mistle otururken **Esne** düğmesine veya **E** tuşuna bas. **Gerin** ve **R** ön patilerini uzattığı hareketi başlatır. **Kendi hâlinde** açıksa ilk esnemenin ardından kendiliğinden gerinir. **U** ile uyuttuğunda, sen uyandırana kadar uyur.

**Uyanış** sekmesinde uyku, uyanma, esneme ve gerinme tek döngüdür. Mistle ilk 3,2 saniyenin ardından esnemeye başlar. Yüzünü yandan görmek için modeli sürükle. Sağ ve sol oklarla birer kare ilerleyip geri dönebilirsin. Filmde kamera esneme sırasında yaklaşır.

Bu sürüm önceki bahçe etkileşimlerini ve dört kürkü içerir. WebGL 2 ile çevrimdışı çalışır. Masaüstündeki 2D kedi ve önceki sürümler ayrı kalır.

## Kucak

[Etkileşimli sürümü aç](out/Mistle-Kucak.html) · [12 saniyelik döngüyü izle](out/Kucak.mp4)

**Bahçe** sekmesinde Mistle uyanık ve otururken gövdesinden tutup yukarı sürükle. Sağa veya sola taşıyıp bırak. Kısa dokunuşla sevebilir, başını sürükleyerek okşayabilirsin. Klavyede **B** ile kaldır, yön tuşlarıyla konumunu değiştir. Tekrar **B** veya **Esc** ile kara bırak.

**Kucak** sekmesinde biri yüksekten, diğeri kara yakın iki iniş var. Modeli sürükleyerek çevir, çift tıklayarak ilk açıya dön. Sağ ve sol oklar birer kare ilerler veya geri gider. Önceki bahçe hareketleri ve üç saniyelik erime bu sürümde de var.

Bu prototip WebGL 2 ile çevrimdışı çalışır. Masaüstündeki 2D kedi ayrı kalır. [Üretim ve kontrol notları](../../docs/tasarim/13-kedi/3d-kis.md)

## Kar tanesi

[Etkileşimli sürümü aç](out/Mistle-Kar-Tanesi.html) · [16,8 saniyelik döngüyü izle](out/Kar-Tanesi.mp4)

**Bahçe** sekmesinde Mistle otururken gökyüzüne dokun veya **K** tuşuna bas. Mistle taneyi ön patisiyle yakalar. Başını hafifçe yana eğer, sonra taneyi koklamak için patisini kendine çeker. Karın ince dalları önce çözülür. Kalan damla parmak ucuna doğru kayarken tüyler ıslanır.

Başına, kulaklarına ve sırtına kar birikince **Silkin** düğmesiyle veya **D** tuşuyla karı dökmesini sağlayabilirsin. Kar yağarken **Kendi hâlinde** açık kalırsa ikisini de kendiliğinden yapar. Uyurken kar onu uyandırmaz.

**Kar tanesi** sekmesinde modeli sürükleyerek çevirebilir, sağ ve sol oklarla kare kare ilerleyebilirsin. Çift tıklayınca başlangıç açısına dönersin. Kar tanesi 202. karede patiye değer. 228. karede erimeye başlar. Üç saniye sonra, 408. karede geriye bir damla su kalır. Silkelenme 513. karede başlar. Hız düğmesi 0,5× ve 0,25× seçeneklerini de sunar.

Bu deneme önceki bahçe hareketlerini içerir. Masaüstü uygulamasından ayrı, WebGL 2 ile çevrimdışı çalışır. Hareketi Azalt açıkken bahçede otomatik oyun ve silkelenme kapalıdır. [Üretim ve kontrol notları](../../docs/tasarim/13-kedi/3d-kis.md)

## Kış bahçesi

[Bahçeyi aç](out/Mistle-Bahce.html) · [33,6 saniyelik döngüyü izle](out/Bahce.mp4)

İmleci bir süre sabit tut. **Kendi hâlinde** açıkken Mistle yaklaşık 6,5 saniye sonra yürümeye başlar. Karda dolaşır, durup etrafına bakar ve yerine döner. Kendiliğinden uyursa bir süre sonra uyanıp gerinir. **Uyut** ile sen uyutursan **Uyandır** komutunu bekler.

Yürürken başına dokunursan adımını tamamlayıp kendini sevdirir. Daha uzun durması için **Bekle**, yürümeyi sürdürmesi için **Devam** düğmesini kullan. **G** gezintiyi yönetir, **R** gerinmeyi başlatır, **A** kendiliğinden hareketleri açıp kapatır. Birlikte bölümündeki sevme, kartopu ve uyku kontrolleri burada da çalışır.

Bahçe, WebGL 2 ile çevrimdışı açılan ayrı bir denemedir. Hareketi Azalt açıkken gezintiyi kendin başlatabilirsin. [Üretim ve kontrol notları](../../docs/tasarim/13-kedi/3d-kis.md)

## Birlikte

[Oyunu aç](out/Mistle-Oyun.html) · [22,8 saniyelik örneği izle](out/Birlikte.mp4)

**Birlikte** sekmesinde imleci gezdir, kedinin başını okşa veya kartopunu ona doğru sürükleyip bırak. Topa dokunmak da oyunu başlatır. Uyuyan kedi okşandığında gözlerini açmadan iç çeker. Uyandırmak için **Uyandır** düğmesini kullan. Klavyede **S** ile sev, **T** ile topu yuvarla, **U** ile uyut veya uyandır. **Esc** atışı iptal eder.

Sahne dört kürkle çevrimdışı çalışır. WebGL 2 gerekir. Etkileşim sırasında kamera sabittir. Diğer üç sekmede modeli döndürebilir ve kareleri inceleyebilirsin. Bu deneme masaüstü uygulamasından ayrı çalışır.

## Kış sahnesi

[Kış oynatıcısı](out/Mistle-Kis.html) tek dosyadır ve çevrimdışı açılır. Üstteki düğmelerden **Uyku**, **Yürüyüş** veya **Kartopu** seç. Alttaki kedi yüzleri aynı pozu koruyarak kürkü değiştirir. Modeli sürükleyerek döndür, çift tıklayarak başlangıç açısına dön. Sağ ve sol oklar birer kare ilerler. Güneş, kar tanesi, ekran ve eklem düğmeleri sırasıyla aydınlatmayı, karı, masaüstü ölçeğini ve iskeleti gösterir.

- [Dört renk](out/Dort-Renk.mp4) · [Yürüyüş](out/Yuruyus.mp4) · [Kartopu](out/Kartopu.mp4)
- Üçer hareket içeren GLB dosyaları [sarman](out/coats/ginger.glb), [gri](out/coats/grey.glb), [siyah](out/coats/black.glb) ve [beyaz](out/coats/white.glb) olarak ayrı kaydedilir. Görüntüleyicide aynı anda tek klip oynat.
- Mac çizicisinin test derlemesinden [uyku](out/Mistle-Metal.mp4), [yürüyüş](out/Yuruyus-Metal.mp4) ve [kartopu](out/Kartopu-Metal.mp4) kayıtları alındı. Kurulu uygulamanın 2D kedisi korunuyor.
- [Kış sahnesinin üretim ve kontrol notları](../../docs/tasarim/13-kedi/3d-kis.md)

## İlk sarman çalışması

Onaylanan sarmanın oturuşu, uykuya geçişi ve uyanışı aşağıdaki dosyalarda korunuyor. Bir döngü 60 kare/sn hızda 520 kare sürer.

### İzleme

- [Etkileşimli model](out/Mistle-3D.html) tek dosyadır. WebGL 2 destekli bir tarayıcıda çevrimdışı açılır. İlk açılışta kedi oturur. Oynat düğmesiyle hareketi başlat.
- **Karşılaştır** aynı zamandaki 2D ve 3D pozları yan yana gösterir. Dar dikey ekranda görüntüler alt alta gelir. **Yandan** bütün gövdeyi gösterir. Yakın plan için **Yüz** veya **Profil** seç. Uyuyan kedinin çenesinin patiye nasıl oturduğunu görmek için **Uyku** ve ardından **Profil** düğmelerine bas. Döndürmek için modeli sürükle. Çift tıklama başlangıç açısını geri getirir.
- **İskelet** eklemleri gösterir. Poz adları seçilen karede durur. Sol ve sağ oklarla birer kare ilerle. Hız düğmesi normal, yarım ve çeyrek hız arasında geçiş yapar.
- [Yakın plan](out/Yakin-Plan.mp4) profilden başlayıp enseyi, yüzü ve çenenin patiye yerleşmesini gösterir. [Karşılaştırma](out/Karsilastirma.mp4) ve [tam boy video](out/Mistle-3D.mp4) aynı hareketi içerir. [Kapak](out/Mistle.png) oturuş pozudur.
- [Animasyonlu GLB](out/Mistle.glb) geometriyi, malzemeleri, 46 eklemi ve tek hareket klibini taşır. Göz kapağı ve ağız hareketleri modele dahildir. Stüdyo ışığı, sahne gölgeleri, göz bebeğinin ince hareketleri ve göz kapağının parıltıyı kısmen örtmesi oynatıcıda ve videolarda görünür. Harici GLB görüntüleyicilerinde ışık ve bakış farklı görünebilir.

## Model

[Araştırma ve uygulama notları](ARASTIRMA.md) gerçek kedilerden alınan referansları, ekiplerin çapraz incelemesini ve iki sürüm arasındaki ölçümleri içerir.

Başın yatay kesitleri tepeyi, alnı, yanakları, burun köprüsünü ve çeneyi ayrı ayrı biçimlendirir. Göz kapakları, burun ve ağız aynı yüzeyin derinliğini izler. Yüz oranları, alındaki üç çizgi, göz parıltısı, beyaz ağız bölgesi ve pembe burun için projedeki [orijinal çizim](../../assets/art/cat.svg) referans alındı. Kısa tüyleri, taranma yönüne göre yüzey dokusuna işledik. Tüyler aynı bölgede sadece parlaklığı değiştirir. Bu sayede yanak, omuz, kalça ve kuyruk boyunca renk sınırları korunur. Her ön bacak omuzdan pati ucuna kadar tek yüzeydir. Ön bacaklarda iki parçalı ters kinematik, kuyrukta sabit uzunluklu 20 parça ve zemin sınırı kullanılır. Arka patiler yerinde kalır. Nefes, bakış, göz kırpma ve kulak hareketleri zamanlanmıştır. Bu bir fizik simülasyonu değildir.

Karşılaştırmanın 2D tarafı, aynı projenin [yatış kaydındaki](../../docs/videolar/kedi-kukla/2026-12-20-pati-60/lying-close.mp4) sarmanın izole edilmiş çizimidir. Kar ve ön plan kaldırıldığı için pati uçları açıktır. 2D görüntünün kaynak çözünürlüğü sınırlıdır. Oynatıcı bu referansı yalnızca karşılaştırmada kullanır.

## Yeniden üretim

Bu klasörde Node.js ve npm ile çalıştır. Film çıktıları için FFmpeg, yerel çizim ve GLB dışa aktarımı için Chrome veya Chromium gerekir. macOS dışındaki kurulumlarda `CHROME` değişkenini tarayıcının çalıştırılabilir dosyasına ayarla.

```sh
npm ci
npm run build:curl
npm run test:curl
npm run film:curl
npm run build:hug
npm run test:hug
npm run film:hug
npm run build:pounce
npm run test:pounce
npm run film:pounce
npm run build:yawn
npm run test:yawn
npm run film:yawn
npm run build:carry
npm run test:carry
npm run film:carry
npm test
npm run build
npm run test:viewer
npm run glb
npm run film
```

`npm test` başın oranlarını, enseyi, burun çıkıntısını ve kapalı gözlerin yüzeyden yüksekliğini kontrol eder. Uyku boyunca 222 karede çenenin ön patiye temasını ölçer. Döngünün tamamında en az bir ön patinin zemine basmasını, çıngırağın patilere uzaklığını ve halkasının tasmayla temasını sınar. Ayrıca eklem sürekliliğini, bacak ve kuyruk uzunluklarını, arka pati konumlarını, göz kapaklarını, kuyruk ucunun dinlenmesini, döngü kapanışını ve hareketli yüzeylerin zemine göre konumunu denetler.

`npm test -- --subframes` aynı sınamaları çeyrek kare aralıklarıyla 2.080 pozda yineler. Bu seçenek özellikle ağır çekim ve kareler arasında elle gezinme için yararlıdır.

`npm run glb` dosyayı tekrar açar. 520 karede eklem konumlarını ve dönüşlerini, bıyıkların dönüşlerini, göz ve ağız hareketlerini ve iskelete bağlı yüzeylerden seçilen noktaları kaynak modelle karşılaştırır.

`npm run build` ve `npm run film` karşılaştırma için teslim edilen HTML dosyasındaki gömülü kareleri okuyabilir. Yeni bir referans için `REFERENCE` değişkeni 0000.png ile 0519.png arasındaki 336 × 204 saydam kareleri içeren klasöre işaret edebilir. Orijinal 1088 × 612 RGBA çıktısının kırpım başlangıcı (336, 408) konumudur. Referans bulunmazsa HTML yalnızca 3D görünümle üretilir. `npm run render` saydam 3D pozlar üretir.
