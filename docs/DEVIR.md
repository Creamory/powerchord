# PowerChord geliştirme devri

## Opus için başlangıç talimatı

PowerChord'un Linux donanım desteğini genişlet ve topluluk sürümüne hazırla.
Önce bu belgeyi, [uyumluluk planını](COMPATIBILITY.md), [mimariyi](ARCHITECTURE.md)
ve [erişim modelini](../SECURITY.md) oku. Çalışma ağacını kontrol et, kullanıcı
değişikliklerini koru. Önce aşağıdaki 1. iş için başarısız bir regresyon testi
yaz, düzeltmeyi uygula, testleri çalıştır ve sonuçları bildir. Sonra sırayla
devam et. Her işi ayrı, incelenebilir bir commit olarak teslim et. Donanım
gerektiren adımları bekliyor diye işaretleyip bağımsız işlere geç.

- Mevcut tasarımı koru. `apps/powerchord-gui/src/**` altında değişiklik yapma.
  IPC genişletmelerini eski istemcilerle uyumlu tut. Arayüz gerektiren işleri ayrıca listele.
- Geliştirme sırasında `sudo`, `systemctl`, `pacman`, `makepkg -si` çalıştırma.
  `/sys`, `/etc`, `/usr` altına yazma. Kurulum, sürücü yükleme ve canlı cihaz
  değişiklikleri ayrı test oturumlarına ait. Otomatik yayın veya push yapma.
- Model adından yazma yeteneği çıkarma. Belgelenmiş çekirdek arayüzlerini kullan.
  Bilinmeyen cihazda fanları firmware yönetsin. Uyuyan dGPU'yu sorguyla uyandırma.
- Her teslimde değişen dosyaları, çalışan testleri, doğrulanmayan cihazları ve
  sıradaki işi yaz. Simülasyon ve geçici sysfs sonuçlarını gerçek cihazdan ayır.

## İlk çalıştırma

Faz 1–5 tabanı `6fd45a4`. ZIP kullanıyorsan önce arşivi aç. Git geçmişi için
asıl depoyu kullan. Arch tarifi yerel Git HEAD içeriğini paketler.
[Derleme bağımlılıklarına](../README.md#quick-start) ek olarak Python 3 gerekir.

```bash
npm --prefix apps/powerchord-gui ci
./scripts/verify.sh
```

Betik kabuk sözdizimini, Svelte kontrolünü, üretim derlemesini, Rust testlerini,
Clippy ve üç release ikilisini denetler. Özel sokette mock daemon başlatır,
CLI ile Low profiline geçer ve JSON yanıtını kontrol eder. Kurulum yapmaz.

## İş sırası ve kabul ölçütleri

### 1. Sensör kaybında fan kontrolünü güvenli bırak

`crates/powerchord-core/src/linux.rs` içinde `read_hwmon_cpu_and_fans`,
`refresh_telemetry` ve `tick` yolunu izle. Eksik sıcaklık sıfıra dönüşebiliyor.
Önce dahili ölçüm geçerliliğini ayır. Özel eğride gerekli ölçüm kaybolursa
manuel komut göndermeyi kes ve desteklenen sürücüde otomatik kontrole dön.
Geri dönüş başarısızsa uyarıyı koru ve yeniden dene. Acer protokolünü
`acer.rs` içinden doğrula. Hazır olmayan donanımda doğrudan PWM yazma.

**Test** — Geçici sysfs üzerinde geçerli sıcaklıktan eksik, bozuk ve aralık
dışı veriye geç. Uyuyan GPU ve gerçekten durmuş fanı ayrı sına. Hatalı veriyle
düşük hız komutu çıkmamalı. Salt okunur kipte dosya değişmemeli. Geçerli veri
geri geldiğinde davranışı ve kapanıştaki firmware devrini test et.

### 2. Sensör keşfini genelleştir

`hwmon*/name`, cihaz yolu, `temp*_label`, `fan*_label` ve kanal numarasını
birlikte değerlendir. CPU paketini çekirdek, SSD, anakart ve GPU'dan ayır.
`thermal_zone*/type` ve `temp` için tanınan kaynaklara dayalı yedek ekle.
Etiketsiz fanı sıraya göre CPU/GPU sayma. Kaynak, birim, geçerlilik ve son
başarılı ölçümü CLI tanısında göster. Sensörleri listelemek için salt okunur,
kişisel veri içermeyen bir tanı çıktısı tasarla.

**Test** — hwmon dizin sırası, kanal numarası ve etiket dili değişsin.
Yinelenen adlar, yalnızca termal bölge, tek fan, üç fan, GPU'suz sistem ve
uyku sonrası yeniden numaralandırma için sabit sonuç bekle.

### 3. Cihaza özgü sabitleri kaldır

`discover_hardware` ve `refresh_telemetry` içindeki 45–140 W, 90 Wh, 5400 RPM
ve RTX 4060 varsayımlarını incele. Referans model değerlerini simülatörde tut.
GPU varlığı tek başına TGP denetimi sağlamaz. AMD, Intel ve NVIDIA için
telemetri ile yazılabilir yetenekleri ayrı keşfet. Çift pil, çıkarılabilir pil,
Lenovo koruma modu ve çakışan eşiklerde kısmi hataları raporla.

**Test** — TGP yetkisi olmayan GPU, iGPU-only, iki farklı pil, kayıp AC,
desteklenmeyen eşik ve birinci pil başarılıyken ikinci pilin yazma hatası.

### 4. Yetki ve kurulum denetimi

`powerchordd/src/main.rs` için `crates/` altına bak. Soket izinlerini,
UID tabanlı erişimi, süreç sahibini, D-Bus profil değişimlerini ve birden çok
oturumu birlikte incele. Aktif yerel oturum ve yönetici politikası tanımla.
Yetkisiz değişiklikleri reddeden testler yaz. Kurulumun yarıda kesilmesi,
yeniden kurulum, önceden maskeli servisler ve kaldırmada geri dönüşü sına.
Kullanıcının yapılandırmasını koru.

### 5. Dağıtım ve yayın

[Uyumluluk tablosunu](COMPATIBILITY.md) gerçek kanıtla doldur. Önce temiz
Arch ve Debian tabanlı ortamlarda CI kur. Fedora ve openSUSE üzerinde paket
bağımlılıklarını doğrula. systemd bulunmayan dağıtımlar için servis yönetimini
dosya kurulumundan ayır. Türkçe ve İngilizce belgeleri eşleştir. Lisans
metinlerini, sürücü kaynak atıflarını ve paket içeriklerini gözden geçir.
Destek kapsamını açıklayan bir sürüm adayı ve geri dönüş rehberi hazırla.
