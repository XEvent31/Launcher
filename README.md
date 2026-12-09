# Tezgah

Minecraft launcher: instance'lar, Vanilla / Fabric / Quilt / Forge / NeoForge, Modrinth'ten mod, modpack, kaynak paketi ve shader kurulumu, Microsoft ve çevrimdışı hesaplar.

Tauri 2 (Rust) + React. Veriler `%APPDATA%\Tezgah` altında.

## Geliştirme

```powershell
npm install
npx tauri dev        # PowerShell'den çalıştır
npx tauri build      # src-tauri/target/release/bundle/nsis altında kurulum dosyası
```

Git Bash'teki `link.exe`, MSVC linker'ını gölgelediği için Rust derlemesi PowerShell'den yapılmalı. Visual Studio C++ araçları ve Windows 11 SDK gerekli.

## Microsoft girişi

Varsayılan: Microsoft'un kendi giriş sayfası (login.live.com) Tezgah içinde ayrı bir pencerede açılır ve resmi Minecraft Launcher'ın genel client ID'siyle (`00000000402b5328`) giriş yapılır. Ayar gerekmez. Bu kimlik Mojang'ın kendi launcher'ına ait; kişisel kullanım içindir, Tezgah dağıtılırsa Mojang bu yolu engelleyebilir.

İsteğe bağlı: Ayarlar > Microsoft girişi alanına Mojang onaylı kendi Azure uygulamanın ID'si yazılırsa giriş sistem tarayıcısında yapılır (authorization code + PKCE, dönüş `http://localhost:<port>`):

1. Azure Portal > Microsoft Entra ID > App registrations > New registration, hesap türü kişisel Microsoft hesaplarını içersin
2. Authentication > Add a platform > "Mobile and desktop applications", redirect URI: `http://localhost`
3. Minecraft API erişimi için Mojang'ın izin formuna başvur (onaylanmayan uygulamalar Minecraft servislerinden 403 alır)

## Yapı

- `src-tauri/src/mojang.rs`: sürüm JSON'ları, kütüphaneler, asset'ler, kural değerlendirme
- `src-tauri/src/java.rs`: Mojang'ın Java runtime'larını indirir
- `src-tauri/src/loaders.rs`: Fabric/Quilt profilleri, Forge/NeoForge installer'ı
- `src-tauri/src/launch.rs`: hazırlık, argümanlar, süreç ve log
- `src-tauri/src/auth.rs`: Microsoft cihaz kodu akışı, çevrimdışı UUID
- `src-tauri/src/modrinth.rs`: arama, bağımlılıklı kurulum, `.mrpack`
- `src/components/Cover.tsx`: instance adından türetilen izometrik arazi kapağı

Tasarım geçişi [unslop](https://x.com/heydamir) (Damir Sokolovsky, CC BY 4.0) yöntemiyle yapıldı.

## Logolar

`src/assets/loaders/` içindeki görseller sahiplerine aittir ve yalnızca hangi loader'ın kullanıldığını göstermek için yer alır:

- `vanilla.png`: Minecraft'ın kendi ikonu (oyunun asset'lerindeki `icons/icon_128x128.png`), © Mojang
- `fabric.png`: FabricMC logosu
- `quilt.svg`: QuiltMC logosu (quiltmc.org)
- `forge.jpg`: MinecraftForge logosu
- `neoforge.png`: NeoForged logosu
