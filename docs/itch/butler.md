# itch.io: butler, проєкт, ключ, секрети

## 1. Проєкт на itch.io
1. Увійди на itch.io → **Dashboard → Create new project**.
2. **Kind of project:** Downloadable. **Classification:** Tools.
3. **Pricing:** *Donation* або *$0 or donate* (безкоштовно, донат за бажанням, мінімум 0).
   Рекомендована сума — на твій розсуд.
4. **Visibility:** поки *Draft* — сторінку видно лише тобі, поки не перевіриш завантаження.
5. Адреса: `https://w1z4r-d.itch.io/glitch-craft` → значення для `ITCH_TARGET`: `w1z4r-d/glitch-craft`.
6. Опис, теги і категорія — у [page.md](page.md).

Канали, які пушить CI: `windows`, `windows-avx2`, `linux`, `linux-appimage`, `linux-deb`, `linux-rpm`,
`mac`. `linux-deb` і `linux-rpm` — це самі файли `.deb` і `.rpm`: з сайту завантажується файл, а не архів. Після першого
пушу на сторінці редагування в кожного файлу постав позначку ОС (зазвичай itch ставить сам за
назвою каналу) і, за бажанням, приховай `windows-avx2` чи `linux` як «додаткові».

## 2. Ключ API
- **itch.io → Settings → API keys → Generate new API key.** Це ключ рівня акаунта: тримай його лише
  в секретах GitHub. Якщо ключ десь засвітився — там же **Revoke**.

## 3. Секрет і змінна в GitHub
`github.com/w133y/glitch-craft` → **Settings → Secrets and variables → Actions**:
- вкладка **Secrets** → *New repository secret*: `BUTLER_API_KEY` = ключ з п. 2;
- вкладка **Variables** → *New repository variable*: `ITCH_TARGET` = `w1z4r-d/glitch-craft`.

Без змінної джоба `itch` пропускається; без секрету вона проходить зеленою з приміткою і нічого не
пушить. Windows пушиться завжди; поки SignPath не підписує програми (`SIGNPATH_API_TOKEN`
і `SIGNPATH_ORGANIZATION_ID`), у лозі є примітка, а SmartScreen при першому запуску попереджає.

## 4. Перевірити, не випускаючи реліз
**Actions → Release → Run workflow** (гілка будь-яка):
- `itch_channels` = `test` (за замовчуванням) — пушить у канали `windows-test`, `mac-test`…;
- `itch_target` — можна вказати окремий **чернетковий** проєкт, напр. `<user>/glitch-craft-test`,
  щоб тестові файли не з'явились на справжній сторінці.

Ручний запуск **не створює** релізу на GitHub (джоба `release` іде лише для тегу). Версія на itch
буде `<версія з Cargo.toml>-<коміт>`. З `itch_channels` = `real` ручний запуск пушить у справжні канали
з версією `v<версія з Cargo.toml>`: так можна залити версію, тег якої вже є. Тестові канали потім видали на сторінці редагування
проєкту (кнопка біля файлу) або вимкни весь тестовий проєкт.

Справжній випуск: тег `v1.2.1` → пуш на itch у канали без суфікса (версія = тег) і чернетка
релізу на GitHub лише з вихідним кодом: програми качають з itch.io.

## 5. butler локально (необов'язково)
- Windows: завантаж butler з <https://itchio.itch.io/butler> (або `https://broth.itch.zone/butler/windows-amd64/LATEST/archive/default`),
  розпакуй, додай теку в PATH.
- `butler login` — відкриє браузер для входу (ключ зберігається в профілі, не в репозиторії).
- Пуш вручну: `butler push <тека> <user>/glitch-craft:windows --userversion v1.2.0`.
- Стан каналів: `butler status <user>/glitch-craft`.
- У теці для пушу має лежати `.itch.toml` (зразки в `packaging/itch/`): він каже itch-застосунку,
  що запускати кнопкою **Launch**.
