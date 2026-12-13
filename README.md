<p align="center">
  <img src="assets/logo.svg" width="96" alt="EasyZapret">
</p>

<h1 align="center">EasyZapret</h1>

<p align="center">
  Zapret, Telegram Proxy и Cloudflare WARP в одном окне<br>
</p>

<p align="center">
  <a href="https://github.com/laciodanya/easyzapret/releases/latest">
    <img src="https://img.shields.io/badge/%D0%A1%D0%BA%D0%B0%D1%87%D0%B0%D1%82%D1%8C_%D0%B4%D0%BB%D1%8F_Windows-5B4BE0?style=for-the-badge&logo=windows&logoColor=white" alt="Скачать для Windows">
  </a>
</p>

<p align="center">
  <a href="https://github.com/laciodanya/easyzapret/releases/latest"><img src="https://img.shields.io/github/v/release/laciodanya/easyzapret?label=%D0%B2%D0%B5%D1%80%D1%81%D0%B8%D1%8F&color=5B4BE0" alt="Версия"></a>
  <a href="https://github.com/laciodanya/easyzapret/releases"><img src="https://img.shields.io/github/downloads/laciodanya/easyzapret/total?label=%D1%81%D0%BA%D0%B0%D1%87%D0%B8%D0%B2%D0%B0%D0%BD%D0%B8%D0%B9&color=5B4BE0" alt="Скачиваний"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/%D0%BB%D0%B8%D1%86%D0%B5%D0%BD%D0%B7%D0%B8%D1%8F-MIT-5B4BE0" alt="Лицензия MIT"></a>
</p>

<p align="center">
  <img src="docs/screenshots/home-dark.png" width="49%" alt="Главный экран, тёмная тема">
  <img src="docs/screenshots/home-light.png" width="49%" alt="Главный экран, светлая тема">
</p>

## Что это

EasyZapret запускает Zapret и прокси для Telegram, а также управляет установленным клиентом Cloudflare WARP. Выберите стратегию и включите Zapret кнопкой на главной.

При первом запуске EasyZapret скачивает нужные компоненты из официальных релизов FlowSeal. [Сборки Zapret для Windows](https://github.com/Flowseal/zapret-discord-youtube)

## Что нового в 0.6.4

- **Zapret 2.0 стал основным.** При обновлении со старого движка EasyZapret запускает переход автоматически. Если у вас уже стоит бета `2.0.0-rc2`, стабильная версия доступна через проверку обновлений.
- **Старый Zapret 1.10.4 остался под рукой.** Переключатель **Старый Zapret** находится в заголовке окна. Стратегии и списки у каждого движка свои.
- **YouTube WS теперь в сервисе.** Режим выбирается в **Zapret → Сервис → YouTube WS**. Оба движка можно установить или переустановить в **Настройки → Компоненты**.

[Все изменения в 0.6.4](CHANGELOG.md#064)

## Установка

1. Откройте [последний релиз](https://github.com/laciodanya/easyzapret/releases/latest) и скачайте `EasyZapret_*_x64-setup.exe`.
2. Запустите установщик. Windows может ругнуться про неизвестного издателя, у меня пока нет платного сертификата. Нажмите **Подробнее → Выполнить в любом случае**.
3. В окне первоначальной настройки скачайте Zapret 2.0. Если нужен прокси, установите там же Telegram Proxy.

Нужна Windows 10 или 11 (x64) и интернет при первом запуске. Приложение само просит права администратора, без них zapret не заработает.

## Что есть внутри

**Главная.** Большая кнопка включает Zapret, под ней выбор стратегии. Рядом такие же кнопки для Telegram Proxy, WARP и Автопилота. Ниже коротко видно, открываются ли Discord, YouTube, Telegram и Cloudflare прямо сейчас.

**Тесты стратегий.** Стратегий в zapret много, и какая из них сработает у вас, заранее не угадать. Тесты прогоняют их по очереди и показывают таблицу стратегия × сервис. Можно проверить только Discord, только YouTube, выбрать несколько стратегий руками или прогнать все.

<p align="center">
  <img src="docs/screenshots/tests.png" width="90%" alt="Результаты теста стратегий">
</p>

**Автопилот.** По расписанию проверяет сервисы. Если что-то отвалилось, не бросается менять стратегию сразу, а сначала перепроверяет. Если интернета нет совсем, ничего не трогает. Если новая стратегия оказалась хуже, возвращает прежнюю. Все решения пишутся в журнал на той же странице.

<p align="center">
  <img src="docs/screenshots/autopilot.png" width="90%" alt="Страница автопилота">
</p>

**Telegram Proxy.** Запускает локальный прокси для Telegram Desktop. Сервер, порт и ключ можно скопировать по отдельности, ключ можно показать, есть ссылка для быстрого подключения.

**Cloudflare WARP.** Включает и выключает WARP, переключает режимы и сбрасывает ключи. Запускает его после Zapret, чтобы они не мешали друг другу. Нужен официальный клиент [Cloudflare WARP](https://one.one.one.one/), других приложений для WARP EasyZapret не поддерживает.

<p align="center">
  <img src="docs/screenshots/telegram.png" width="49%" alt="Telegram Proxy">
  <img src="docs/screenshots/warp.png" width="49%" alt="Cloudflare WARP">
</p>

**Ещё в приложении**

- установка Zapret как службы Windows и свои списки доменов и IP.
- обмен настройками и списками через короткий ключ `EZ-…` рядом с кнопкой обновлений.
- автозапуск с Windows и работа из трея.
- обновление приложения и компонентов прямо из окна, кнопка проверки в правом верхнем углу.
- логи по каждой части и отчёт для GitHub одной кнопкой.
- светлая, тёмная и системная тема, русский и английский.

## Если что-то не работает

**Zapret не запускается или пропал `WinDivert64.sys`.** Проверьте журнал Zapret и карантин антивируса. Если отсутствует `winws2.exe`, `winws.exe` или драйвер WinDivert, переустановите нужный движок в **Настройки → Компоненты**.

**Часть сайтов грузится нестабильно.** Включите DNS-over-HTTPS в Windows или браузере, обычно хватает `1.1.1.1` или `8.8.8.8`.

**Не грузятся фото и видео в Telegram через прокси.** В настройках прокси в Telegram удалите записи DC → IP и оставьте только `4:149.154.167.220`. Не помогло, очистите список полностью.

**WARP работает нестабильно.** Попробуйте режим WARP + DoH и сбросьте ключи на странице WARP. Проверьте, не стоят ли рядом ExitLag, GearUP или другой обход, они конфликтуют. Если и это не помогло, сбросьте сетевые настройки Windows и перезагрузитесь.

**Нашли баг.** Откройте **Логи → Отчёт для GitHub**, скопируйте отчёт и приложите к [новому issue](https://github.com/laciodanya/easyzapret/issues/new). С отчётом разобраться в разы быстрее.

## Где лежат данные

Компоненты, настройки и логи хранятся отдельно от приложения, обычно в `C:\EasyZapret`. Точный путь виден в **Настройки → Папка данных**.

```text
C:\EasyZapret\
├── zapret2\
├── zapret\
├── tg-ws-proxy\
├── logs\
├── tmp\
└── config.json
```

## Сборка из исходников

Нужны Node.js, Rust и WebView2. Установщик собирается на Windows.

```bash
npm install
npm run tauri dev
npm run tauri build
```

Интерфейс на React и TypeScript, бэкенд на Rust и Tauri 2, установщик через NSIS.

## Благодарности

- bol-van за [Zapret](https://github.com/bol-van/zapret) и [Zapret 2](https://github.com/bol-van/zapret2).
- FlowSeal за сборки zapret-discord-youtube и tg-ws-proxy.
- [hyperion-cs/dpi-checkers](https://github.com/hyperion-cs/dpi-checkers) за набор DPI-чекеров.

Лицензии сторонних компонентов описаны в [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

EasyZapret — независимый пользовательский проект. Пользуйтесь на свой риск и соблюдайте законы своей страны.
