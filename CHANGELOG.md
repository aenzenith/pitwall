# Changelog

## [1.54.2](https://github.com/aenzenith/pitwall/compare/v1.54.1...v1.54.2) (2026-12-31)


### Bug Fixes

* **backup:** an import tells the radio which tools it has ([1dd7bb6](https://github.com/aenzenith/pitwall/commit/1dd7bb617db22f19cb5dfb109bd09cfbf9de8429))
* **laps:** closing a result early closes the session it was opening ([3499efb](https://github.com/aenzenith/pitwall/commit/3499efb02e273f09ed7f1ab7f616cebfff985cc2))
* **notifications:** a permission request is told though another session ends ([309fdf8](https://github.com/aenzenith/pitwall/commit/309fdf8c32e32347a6099ebd4d007ba0b970ef19))
* **phone:** a terminal takes the window's size of now once the phone lets go ([de9a836](https://github.com/aenzenith/pitwall/commit/de9a83625e9cf7b69cfe634825ce895c892d5d79))

## [1.54.1](https://github.com/aenzenith/pitwall/compare/v1.54.0...v1.54.1) (2026-12-29)


### Improvements

* **chat:** ↑ edits the queued message ([1058ab0](https://github.com/aenzenith/pitwall/commit/1058ab0bdc1eb62d24711a09a5494b3a9ab545df))

## [1.54.0](https://github.com/aenzenith/pitwall/compare/v1.53.0...v1.54.0) (2026-12-28)


### Features

* **appearance:** the light theme picks its ground too ([e428e27](https://github.com/aenzenith/pitwall/commit/e428e27c11aed4d5a4cbb053f52d0e54e81f184b))
* **mail:** a name of its own for what an account sends ([44d9d39](https://github.com/aenzenith/pitwall/commit/44d9d39de8c2683a362e1ccd0fc9aa39701c5c4b))


### Bug Fixes

* **agents:** a session idle for a day stays tied to its process ([6a9711d](https://github.com/aenzenith/pitwall/commit/6a9711d0582ac32f8d308af43bc5f081969c9571))
* **board:** a card's images outlive a board that couldn't be written ([f5d1558](https://github.com/aenzenith/pitwall/commit/f5d1558f9f4e428a5beb8fdc2ba2e6c921729933))
* **chat:** a picked agent, style and pictures hold ([8542bbc](https://github.com/aenzenith/pitwall/commit/8542bbc4153ed352b656731e9653e30d675f4f65))
* **checkpoint:** runs that wait and projects not read have their groups ([e6f9519](https://github.com/aenzenith/pitwall/commit/e6f9519a8847b1caf09a5593ab76a5eba1e0219f))
* **files:** the keyboard stays with the window it is in ([c736ee3](https://github.com/aenzenith/pitwall/commit/c736ee3e749c4dff682cead78b1939754331e798))
* **fuel:** a refill on another day is told with its day ([8b4aada](https://github.com/aenzenith/pitwall/commit/8b4aada14c71fcd1ece7e967d9f0d4445c674483))
* **google-chat:** older messages, drafts and what an agent sent hold ([70daf11](https://github.com/aenzenith/pitwall/commit/70daf11a051debcbd3f27f890edd077906e72317))
* **input:** what is typed goes where it was meant ([3e4e2b5](https://github.com/aenzenith/pitwall/commit/3e4e2b557eec0db0290d3aa0e697c5cd230abd9b))
* **laps:** a moment the user skipped stays skipped ([72c2d80](https://github.com/aenzenith/pitwall/commit/72c2d80eb7e058492055fbc6765cf08931255e94))
* **mail:** a message that didn't go is told of ([213ccad](https://github.com/aenzenith/pitwall/commit/213ccade251be27a97b8976b0bba130f8a9782b3))
* **settings:** a small file that can't be read is set aside ([2fc3772](https://github.com/aenzenith/pitwall/commit/2fc377260fcb564334e2a9a51bab7033683acbf4))
* **waiting:** every surface counts the sessions that wait ([10a6c38](https://github.com/aenzenith/pitwall/commit/10a6c38d7c93e5e3d5ecc53f60e4497188708112))
* **window:** the pages fit a narrow window ([324a2f3](https://github.com/aenzenith/pitwall/commit/324a2f320fc5c07e99eaf152be03aa35827f4b96))


### Improvements

* **radio:** the tools stand in groups in Settings ([18cec39](https://github.com/aenzenith/pitwall/commit/18cec398aa567c840cdc5c21fc9bcdad53d02454))
* **ui:** the canvases are in the quick switcher ([c304e4e](https://github.com/aenzenith/pitwall/commit/c304e4ea818873cb54d98865d0cb91e226cac1e3))

## [1.53.0](https://github.com/aenzenith/pitwall/compare/v1.52.0...v1.53.0) (2026-12-27)


### Features

* **google-chat:** Google Chat opens in Pitwall, and agents can write there ([e92d661](https://github.com/aenzenith/pitwall/commit/e92d661f3fc431c38937b6d71076f83069df6a26))


### Bug Fixes

* **chat:** file links in an answer open ([d949916](https://github.com/aenzenith/pitwall/commit/d949916c8a229b4e02b0044d307de49113628722))
* **cli:** a command stopped with ^C can be run again at once ([db04989](https://github.com/aenzenith/pitwall/commit/db04989777965aa57200be60e3e1a99e46bc33c8))

## [1.52.0](https://github.com/aenzenith/pitwall/compare/v1.51.2...v1.52.0) (2026-12-26)


### Features

* **chat:** Antigravity joins the chat, and Codex's chat does more ([9631128](https://github.com/aenzenith/pitwall/commit/9631128ed53d45635b5270bb8c2edc7ac93850c1))
* **overview:** Claude's question about a closed sandbox path is answered from the call ([8b3a800](https://github.com/aenzenith/pitwall/commit/8b3a8005755c16cdc6cb1b476fcb3456ac411e1d))


### Bug Fixes

* **chat:** a message sent to an agent never lands in the shell it left ([73ad290](https://github.com/aenzenith/pitwall/commit/73ad290f3d9e5a2bc7c7f8926e26403dd9070e65))
* **claude:** a finished Claude no longer looks stuck on a permission ([2ce6e02](https://github.com/aenzenith/pitwall/commit/2ce6e0282c52f8c5ff8509e90a0c65efa8ac89ad))
* **codex:** a tab comes back with the chat it showed after /new ([eb02279](https://github.com/aenzenith/pitwall/commit/eb0227908e8962874cb22660cc6f9a8e008f01ec))
* **codex:** a turn left running by /new keeps its session at work ([bd1a384](https://github.com/aenzenith/pitwall/commit/bd1a3844e78e4ef0befd0189df64c3c3ab4da2b2))
* **phone:** a key sent late from the phone never reaches the shell ([582f976](https://github.com/aenzenith/pitwall/commit/582f976f6811cd9063927450779bd134241432ae))
* **phone:** keys for an agent that ended stay out of its shell on Linux too ([19477b0](https://github.com/aenzenith/pitwall/commit/19477b0641f49e0b4660f35c80999cc9cb16c527))

## [1.51.2](https://github.com/aenzenith/pitwall/compare/v1.51.1...v1.51.2) (2026-12-25)


### Bug Fixes

* **phone:** a turn marked as seen on a paired phone stops waiting here too ([7ba5b88](https://github.com/aenzenith/pitwall/commit/7ba5b889f9ebcf9314b2c093ed158a76ffacb778))


### Improvements

* **phone:** a paired phone is told when Delta is at work ([f5b938a](https://github.com/aenzenith/pitwall/commit/f5b938a5dee878124219a6af9dd32e581c94c10e))

## [1.51.1](https://github.com/aenzenith/pitwall/compare/v1.51.0...v1.51.1) (2026-12-25)


### Improvements

* **chat:** a queued message waits while it is edited and shows its pictures ([48ee1e1](https://github.com/aenzenith/pitwall/commit/48ee1e1cc881946dd22936ed1cd7520db6b9ba7a))
* **clickup:** a card's tag and its dialog open the task in Pitwall ([8e43b0a](https://github.com/aenzenith/pitwall/commit/8e43b0a5573d270172527fb24ba86a80257887ba))

## [1.51.0](https://github.com/aenzenith/pitwall/compare/v1.50.1...v1.51.0) (2026-12-25)


### Features

* **clickup:** a card's task opens and is worked on inside Pitwall ([11f0bce](https://github.com/aenzenith/pitwall/commit/11f0bce069025aa259fa1bfdaab53c8f7c4b5c18))


### Bug Fixes

* **mail:** a link clicked in a mail opens in the browser on macOS ([8f2be99](https://github.com/aenzenith/pitwall/commit/8f2be992dc8174b57e13dd9a6b767af9a567f303))


### Improvements

* **canvas:** ⌘R reads the canvas shown again ([042e373](https://github.com/aenzenith/pitwall/commit/042e373c8a60258b01b077134b04f98979f20ccd))

## [1.50.1](https://github.com/aenzenith/pitwall/compare/v1.50.0...v1.50.1) (2026-12-25)


### Bug Fixes

* **board,chat:** pictures, files and an agent's note are no longer lost ([1869b76](https://github.com/aenzenith/pitwall/commit/1869b76d5661e03debfb14dcf565bd1673d43042))
* **chat:** resting chats come back resting after a restart ([52dbf54](https://github.com/aenzenith/pitwall/commit/52dbf54ef4078257bd2f1e160445215093a91cb4))
* **checkpoint:** approvals stay when a host can't be read ([2c82841](https://github.com/aenzenith/pitwall/commit/2c828415c7710bfd5d781255f451a866a85066e7))
* **codex:** each account tells of its own hook and its own sync ([047431e](https://github.com/aenzenith/pitwall/commit/047431e2f6fba3055eecdec29769940c100c5a2f))
* **codex:** sessions archived the same day count towards the usage ([1bfe41d](https://github.com/aenzenith/pitwall/commit/1bfe41d372b44286627559afb548880c984c4300))
* **files:** files with mixed line endings no longer show as changed ([d66b426](https://github.com/aenzenith/pitwall/commit/d66b42650e2ec678e85605272f522e68c02f3f20))
* **hooks:** an edit by another program is never written over ([a823d08](https://github.com/aenzenith/pitwall/commit/a823d08f87dd1df0e762cc855fd16cd23ab18387))
* **laps:** work a usage limit cut is told as cut ([c07a4af](https://github.com/aenzenith/pitwall/commit/c07a4afc759cb7f8462cabf9fd88ae6cae0deb25))
* **mail:** a draft opened again keeps its signature in place ([e2f018d](https://github.com/aenzenith/pitwall/commit/e2f018dccaefd406382299fe42033dbc14bc271a))
* **shortcuts:** a shortcut being recorded lets go of the keys ([c924000](https://github.com/aenzenith/pitwall/commit/c9240004990346ec9aedc53f9e54c8c8c6655445))
* **terminal:** what is typed while a session wakes keeps its order ([bdf8ecd](https://github.com/aenzenith/pitwall/commit/bdf8ecd819b8270f16ff6f38771444017f5546c1))


### Improvements

* **captures:** the card's agent picks the pages of Before / After ([bbf201c](https://github.com/aenzenith/pitwall/commit/bbf201cddedaecd6dd718a13b56cb5b63de41bf9))


### Performance

* **git:** a fetch no longer reads every project again ([7e41408](https://github.com/aenzenith/pitwall/commit/7e41408e304e6da917ed779fc7f6ce484dfc34a2))

## [1.50.0](https://github.com/aenzenith/pitwall/compare/v1.49.0...v1.50.0) (2026-12-24)


### Features

* **board:** a night shift gives the cards you lined up while you are away ([4bcb015](https://github.com/aenzenith/pitwall/commit/4bcb015262d4ad7294fbe5fe24bc3da1af0326a4))
* **board:** another agent takes a second look at a finished card ([4bcb015](https://github.com/aenzenith/pitwall/commit/4bcb015262d4ad7294fbe5fe24bc3da1af0326a4))
* **garage:** the Disk tab clears the folders a project can make again ([4bcb015](https://github.com/aenzenith/pitwall/commit/4bcb015262d4ad7294fbe5fe24bc3da1af0326a4))
* **laps:** a job can wait for an event instead of a time ([4bcb015](https://github.com/aenzenith/pitwall/commit/4bcb015262d4ad7294fbe5fe24bc3da1af0326a4))
* **overview:** a project's pages are shown before and after a card's work ([4bcb015](https://github.com/aenzenith/pitwall/commit/4bcb015262d4ad7294fbe5fe24bc3da1af0326a4))


### Improvements

* **canvas:** closing with unsent decisions asks in a dialog ([7871682](https://github.com/aenzenith/pitwall/commit/78716820018a8813a6eeadcc3316ca245b2a0521))

## [1.49.0](https://github.com/aenzenith/pitwall/compare/v1.48.5...v1.49.0) (2026-12-24)


### Features

* **phone:** canvases open on a paired phone and take their answer there ([23a64f1](https://github.com/aenzenith/pitwall/commit/23a64f1d587bba50c2d0e0bb7ab298b87577f3ef))


### Bug Fixes

* **chat:** a message's picture sometimes showed as "1 attachment" ([a3f9af0](https://github.com/aenzenith/pitwall/commit/a3f9af059dc7c616b963fcbdc12d3bdf1c48582c))
* **chat:** the projects folder asked for permission before every chat ([3e22680](https://github.com/aenzenith/pitwall/commit/3e22680aa3b5d6cb6778ae03dabea0465694216a))

## [1.48.5](https://github.com/aenzenith/pitwall/compare/v1.48.4...v1.48.5) (2026-12-24)


### Improvements

* **canvas:** answered and closed canvases stay in the list as its past ([028c3ae](https://github.com/aenzenith/pitwall/commit/028c3aeb65eca9da83af0e12a638ef822102efcc))

## [1.48.4](https://github.com/aenzenith/pitwall/compare/v1.48.3...v1.48.4) (2026-12-24)


### Improvements

* **canvas:** canvases open by themselves, from one row in the sidebar ([7003d16](https://github.com/aenzenith/pitwall/commit/7003d16bd8f0d653a7a73886ba2e37c3e86cc3cf))

## [1.48.3](https://github.com/aenzenith/pitwall/compare/v1.48.2...v1.48.3) (2026-12-24)


### Bug Fixes

* **window:** a double click on the window's bar fills the screen again ([6ed5477](https://github.com/aenzenith/pitwall/commit/6ed54776b5f066afb1d907522982efbd89488c13))

## [1.48.2](https://github.com/aenzenith/pitwall/compare/v1.48.1...v1.48.2) (2026-12-23)


### Bug Fixes

* **canvas:** a canvas leaves the sidebar when its tab is closed ([778954c](https://github.com/aenzenith/pitwall/commit/778954c068cfadfeafb1cbbf88e417797914e1ef))

## [1.48.1](https://github.com/aenzenith/pitwall/compare/v1.48.0...v1.48.1) (2026-12-23)


### Improvements

* **canvas:** canvases open inside Pitwall and their questions are easy to read ([02ef5d9](https://github.com/aenzenith/pitwall/commit/02ef5d9e4e33c286fc1c16eaed641afe76914fbf))

## [1.48.0](https://github.com/aenzenith/pitwall/compare/v1.47.0...v1.48.0) (2026-12-23)


### Features

* **chat:** a Codex chat can be started from a project's menu and the Overview ([c2b0dbd](https://github.com/aenzenith/pitwall/commit/c2b0dbd30523de05b0e5c76adca5e634e0ffa21c))
* **phone:** images can be sent from the phone into a chat or an agent's terminal ([cb63f75](https://github.com/aenzenith/pitwall/commit/cb63f7579d5df83a5471d529c67c23910e765ea9))
* **phone:** the phone app pairs with Pitwall on Windows ([742d6d6](https://github.com/aenzenith/pitwall/commit/742d6d6d07f3f46bdde9efd0c3d7a32fd983f03a))
* **windows:** terminals and chats outlive Pitwall on Windows ([40b1801](https://github.com/aenzenith/pitwall/commit/40b1801018bd025d96cb71b39ade1aff22eb4ceb))


### Bug Fixes

* **agents:** Codex is no longer taken for done in the middle of its turn ([d440200](https://github.com/aenzenith/pitwall/commit/d440200ce481b5976ba559abe99a48b8f71a606f))
* **chat:** a message, an answer or a tab that didn't go is no longer lost without a word ([1b31233](https://github.com/aenzenith/pitwall/commit/1b312331af652f4d817cd2e23165286991bb0ab1))
* **checkpoint:** old runs and reviews are no longer told as news after a failed read ([09bdb6b](https://github.com/aenzenith/pitwall/commit/09bdb6b6b0e1123280c84675f9d76abf8f1646de))
* **input:** the Enter that ends a composition no longer sends, saves or answers ([46ed865](https://github.com/aenzenith/pitwall/commit/46ed865f39e4ff124d10f06455ccaec590127d7b))
* **laps:** a lap held for the week's fuel waits for the week's refill ([164463f](https://github.com/aenzenith/pitwall/commit/164463ff1a08b026b0f7aa621571a0bb787ac51d))
* **mail:** files of a forward that was closed no longer take up the room of new attachments ([8be34ed](https://github.com/aenzenith/pitwall/commit/8be34ed3b33cb6baeba332dad62af1aed76a3eb7))
* **mail:** forwards keep their attachments and mail that came while away is announced ([cf2dd09](https://github.com/aenzenith/pitwall/commit/cf2dd09dba5e1895d27cac668c9a0a7808f130c1))
* **phone:** a key pressed right after sending images is no longer refused ([3be0b16](https://github.com/aenzenith/pitwall/commit/3be0b16eda533b37067bb7f31a61facdc27087a1))
* **phone:** a phone's connection ends on time on Windows too ([4f806e4](https://github.com/aenzenith/pitwall/commit/4f806e4cc60636cb3dd3d0e16f949354788f2a60))
* **platform:** Windows and Linux no longer read Mac words or offer switches that do nothing ([778d84b](https://github.com/aenzenith/pitwall/commit/778d84b4e128715d18ffd85812cb07192fa95a97))
* **windows:** a kept tab whose holder is gone is opened again after a restart ([e794a0c](https://github.com/aenzenith/pitwall/commit/e794a0cdf3ef27e9f9c5aa7dae235a479b369394))
* **windows:** uninstalling the .msi takes Pitwall's hooks and radio out of the agents ([3b47417](https://github.com/aenzenith/pitwall/commit/3b474178b547d8c25e99bde45e4f6360d5cdab6d))


### Performance

* the checkpoint, Mail, file comparison and the phone's door do less work ([bcdd273](https://github.com/aenzenith/pitwall/commit/bcdd273df9faaafc8921ec70a28c9341db9eeec5))

## [1.47.0](https://github.com/aenzenith/pitwall/compare/v1.46.1...v1.47.0) (2026-12-22)


### Features

* **canvas:** an agent's page opens in Pitwall and your decisions go back to its session ([bc66d5b](https://github.com/aenzenith/pitwall/commit/bc66d5b7552b8b2df9c44020483f6476a827786c))
* **chat:** a finished session's changes are committed from its line, the call or the chat ([e34455f](https://github.com/aenzenith/pitwall/commit/e34455f6e17ae9f3783f5c9b276198c9a718ac39))
* **cli:** the pitwall command works on Linux ([0b1c21c](https://github.com/aenzenith/pitwall/commit/0b1c21cfa829af92ca631bd4c54c4d0977176d26))
* **cli:** the pitwall command works on Windows ([be27bd1](https://github.com/aenzenith/pitwall/commit/be27bd1e1d003bd661d3d0a2911bf8ec3462b601))
* **files:** Windows and GNOME wait for unsaved files before the session ends ([04c70e4](https://github.com/aenzenith/pitwall/commit/04c70e4146ac2ab5572b078f58089192a1f1f91e))
* **flag:** the chequered flag says how long each thing has waited ([e34455f](https://github.com/aenzenith/pitwall/commit/e34455f6e17ae9f3783f5c9b276198c9a718ac39))
* **laps:** a lap keeps a Linux computer awake while it runs ([e59e2aa](https://github.com/aenzenith/pitwall/commit/e59e2aaca9dfba24d27789ab961c0169feab432b))
* **laps:** Claude's laps can run in a tab on Windows ([ebee1ff](https://github.com/aenzenith/pitwall/commit/ebee1ff350047da9ea4ada99999b15ab058a00e1))
* **links:** pitwall:// links work on Windows and Linux ([010dd6b](https://github.com/aenzenith/pitwall/commit/010dd6b32b74c114a561fe3c246753b66965dc61))
* **linux:** global shortcuts work under Wayland ([525334a](https://github.com/aenzenith/pitwall/commit/525334a2bc3b9c9298923f120b9ec085e647706d))
* **linux:** the mini tower follows every workspace and stands beside a panel, and the quick switcher has its cut corners ([09bf129](https://github.com/aenzenith/pitwall/commit/09bf1296fcfcdc3b325c2e205c832af01de91a56))
* **notifications:** the phone channel waits for a locked screen on Windows and Linux ([61d8d1c](https://github.com/aenzenith/pitwall/commit/61d8d1cb7109c94243d974c68814fc10335a0a0a))
* **overview:** each agent's fuel can be left out of the Fuel panel ([5c42221](https://github.com/aenzenith/pitwall/commit/5c42221b132f9415d2cd08fc4ae7868de275f9c1))
* **overview:** go through what waits on you one by one, and send cut sessions on ([e34455f](https://github.com/aenzenith/pitwall/commit/e34455f6e17ae9f3783f5c9b276198c9a718ac39))
* **setup:** the first run shows whether Windows lets notifications through ([5786f0b](https://github.com/aenzenith/pitwall/commit/5786f0b6957fe7e0b0c6054db63f56a473fc24d7))
* **terminal:** a first job reaches the agent by itself on Windows ([963f5d4](https://github.com/aenzenith/pitwall/commit/963f5d41402d8dd533d22dec9b116668a029ea1f))
* **terminal:** a new terminal's shell can be picked on macOS and Linux ([f7cad2b](https://github.com/aenzenith/pitwall/commit/f7cad2b7f9a74fd8d8ec7b1d773313511ca4a692))
* **terminal:** pictures reach an agent's tab on Windows ([6344ea9](https://github.com/aenzenith/pitwall/commit/6344ea979394645c68515d2515a3e1e47026067b))


### Bug Fixes

* **antigravity:** a closed session no longer stays on the Overview ([6440410](https://github.com/aenzenith/pitwall/commit/644041031e74344ab003420a7653c601b3d6b7bc))
* **mail:** a long mail is no longer blank on Linux ([733f7e8](https://github.com/aenzenith/pitwall/commit/733f7e8af7be02aee6f8bfa85ba09392f8987106))

## [1.46.1](https://github.com/aenzenith/pitwall/compare/v1.46.0...v1.46.1) (2026-12-22)


### Bug Fixes

* **chat:** a long chat no longer grows the window's memory with every tool call ([3915dcf](https://github.com/aenzenith/pitwall/commit/3915dcf22daff8c3c82836623bbd3a27ee982386))
* **fuel:** a new model's cost no longer waits for an update ([15d0468](https://github.com/aenzenith/pitwall/commit/15d04684d995d3452b6ff9b27b4c58fa47b750f9))


### Improvements

* **codex:** the models offered are the ones Codex itself lists ([b188f5e](https://github.com/aenzenith/pitwall/commit/b188f5eafa4b7a063b73f815ce6375a13bfa6abd))

## [1.46.0](https://github.com/aenzenith/pitwall/compare/v1.45.0...v1.46.0) (2026-12-22)


### Features

* **fuel:** Antigravity's fuel shows beside Claude's and Codex's ([4e8ef48](https://github.com/aenzenith/pitwall/commit/4e8ef489dd26081fe0d6297c4f0c1d29221ae84d))


### Bug Fixes

* **phone:** a dialog that didn't change takes the phone's answer, and a new address keeps the Mac ([61838e9](https://github.com/aenzenith/pitwall/commit/61838e9708fab7b2795bb76d6cb7a19d6580989e))
* **radio:** a call from Antigravity knows its own session and tab ([4a43893](https://github.com/aenzenith/pitwall/commit/4a4389331b1088dcbb6fd6f76d75a76f46b87d11))

## [1.45.0](https://github.com/aenzenith/pitwall/compare/v1.44.0...v1.45.0) (2026-12-22)


### Features

* **agents:** Antigravity's CLI is followed, started and given cards beside Claude and Codex ([2142c2d](https://github.com/aenzenith/pitwall/commit/2142c2d7ea25fbca15805c0edd7c632a4249951c))

## [1.44.0](https://github.com/aenzenith/pitwall/compare/v1.43.3...v1.44.0) (2026-12-21)


### Features

* **terminal:** what Claude and Codex say of themselves over OSC 7501 is shown on their tabs ([2d6e08a](https://github.com/aenzenith/pitwall/commit/2d6e08ab36116b45386882b5595fcb14cb862488))


### Bug Fixes

* **agents:** a newer Pitwall's agent no longer falls back to Claude ([b036da0](https://github.com/aenzenith/pitwall/commit/b036da05dd48aa07f206b3b34207f9b2bde2678d))
* **agents:** chats come back as they stood, and what the folding left open is closed ([27f03ff](https://github.com/aenzenith/pitwall/commit/27f03fff4db96c422b5770a16e7d4a238bbc756e))

## [1.43.3](https://github.com/aenzenith/pitwall/compare/v1.43.2...v1.43.3) (2026-12-20)


### Bug Fixes

* **laps:** the VS Code extension took a finished lap for a turn waiting on the user ([8d284d8](https://github.com/aenzenith/pitwall/commit/8d284d8a84e77bc3a4f249b0876ec0b0e59778c0))

## [1.43.2](https://github.com/aenzenith/pitwall/compare/v1.43.1...v1.43.2) (2026-12-20)


### Improvements

* **phone:** the phone's Overview names each session as its tab on the Mac does ([2cb9e28](https://github.com/aenzenith/pitwall/commit/2cb9e283620ef151e0d3ccec9bf0b3a0f625d53a))

## [1.43.1](https://github.com/aenzenith/pitwall/compare/v1.43.0...v1.43.1) (2026-12-20)


### Bug Fixes

* **phone:** a long chat opens on the phone without cutting the line ([d8fce17](https://github.com/aenzenith/pitwall/commit/d8fce179745efdbe1620ef52acaa508c4900c875))


### Improvements

* **phone:** the phone answers every chat card and dialog the Mac does ([9c40450](https://github.com/aenzenith/pitwall/commit/9c404506f4d320f0555ef8b19b94f543be28f8a9))

## [1.43.0](https://github.com/aenzenith/pitwall/compare/v1.42.7...v1.43.0) (2026-12-19)


### Features

* **board:** a card opens a new ClickUp task in its project's list ([01c0dc7](https://github.com/aenzenith/pitwall/commit/01c0dc7da22871cdad33dddc1a578a9d3a5c5e45))
* **phone:** a paired phone is woken when Pitwall has news for it ([0123541](https://github.com/aenzenith/pitwall/commit/012354121936dd967df9cb1094218c1c31b32291))
* **phone:** a paired phone types by voice through this Mac's whisper ([41b129b](https://github.com/aenzenith/pitwall/commit/41b129b04eda9639a071191e5c70dec6e802b4ac))
* **phone:** Pitwall answers a paired phone over the local network or Tailscale ([4e225bb](https://github.com/aenzenith/pitwall/commit/4e225bbe4cb211dabdb83394344ba76591d04670))
* **phone:** Settings › Phone links to the phone app's download page ([3d8b7d7](https://github.com/aenzenith/pitwall/commit/3d8b7d72a242386bf246822783a2cd450346ddb0))

## [1.42.7](https://github.com/aenzenith/pitwall/compare/v1.42.6...v1.42.7) (2026-12-18)


### Bug Fixes

* **chat:** the chat's card no longer stays over the collapsed terminals ([23d34b6](https://github.com/aenzenith/pitwall/commit/23d34b66c8db31f09cd05d27002dbddd4f0e77e6))

## [1.42.6](https://github.com/aenzenith/pitwall/compare/v1.42.5...v1.42.6) (2026-12-18)


### Bug Fixes

* **chat:** an edited queued message no longer stays queued as it was ([93c25d4](https://github.com/aenzenith/pitwall/commit/93c25d4745c66b723c05e800a5acd117b2d68081))

## [1.42.5](https://github.com/aenzenith/pitwall/compare/v1.42.4...v1.42.5) (2026-12-18)


### Bug Fixes

* **board:** a card no longer opens with its whole title selected ([d919536](https://github.com/aenzenith/pitwall/commit/d919536617b57c49c576b02d386cb9ab5a341594))
* **chat:** a side question keeps the keyboard while Claude waits behind it ([8f4d9c3](https://github.com/aenzenith/pitwall/commit/8f4d9c39b5dfec9b0e9e71431764fe1df97a9ccd))
* **day:** the week's share shows on days a second account worked, and Codex's beside it ([dd8acb9](https://github.com/aenzenith/pitwall/commit/dd8acb9ecfc273392a55500fdb044d2ecb2dc57e))
* **markdown:** bold text no longer shows up in italics ([d588d8f](https://github.com/aenzenith/pitwall/commit/d588d8f3d6fd65ca6501dc5611ba10bab4ba75fb))
* **terminal:** messages reach Claude and Codex terminals again ([9f3d067](https://github.com/aenzenith/pitwall/commit/9f3d067c55403491cab1bdca68c0e5b98e116846))


### Improvements

* **terminal:** the project column is dragged wider or narrower, as the history is ([6be4e84](https://github.com/aenzenith/pitwall/commit/6be4e8407eda88b2570da1c54a202e05b9115329))

## [1.42.4](https://github.com/aenzenith/pitwall/compare/v1.42.3...v1.42.4) (2026-12-17)


### Bug Fixes

* **deps:** katex and mermaid are past katex's prototype pollution advisory ([d84de62](https://github.com/aenzenith/pitwall/commit/d84de62ba6288fdb3994cd2c9ff111a5e022993a))
* **markdown:** a crafted Markdown text no longer freezes the page ([5d8ccfa](https://github.com/aenzenith/pitwall/commit/5d8ccfaa4cb9a01916620c008f1dd92d2bc6b166))
* **terminal:** a project's row no longer stays lit after a right-click ([cb1c720](https://github.com/aenzenith/pitwall/commit/cb1c720fdc2a7cbda84021e337aaf5d5e4d9e7e5))

## [1.42.3](https://github.com/aenzenith/pitwall/compare/v1.42.2...v1.42.3) (2026-12-17)


### Bug Fixes

* **codex:** an MCP tool's approval in a Codex chat can be kept for good ([d17413b](https://github.com/aenzenith/pitwall/commit/d17413b54a72a939c0ea1b3f58f00569939baaad))

## [1.42.2](https://github.com/aenzenith/pitwall/compare/v1.42.1...v1.42.2) (2026-12-16)


### Bug Fixes

* **codex:** a Codex turn asleep in Persistent mode is never rested or closed as idle ([ba33a8b](https://github.com/aenzenith/pitwall/commit/ba33a8b0e9e32884db11df606221856bf7e1fa2a))

## [1.42.1](https://github.com/aenzenith/pitwall/compare/v1.42.0...v1.42.1) (2026-12-16)


### Improvements

* **board:** the project picker opens on the favourites and the open projects ([92d1e17](https://github.com/aenzenith/pitwall/commit/92d1e17d14ce156c3d812676ba5e3b9c498712bd))

## [1.42.0](https://github.com/aenzenith/pitwall/compare/v1.41.0...v1.42.0) (2026-12-15)


### Features

* **overview:** a command auto mode blocked is allowed from the Overview's call ([42db6f8](https://github.com/aenzenith/pitwall/commit/42db6f83bcf34ddc3b7eb508b074cde85adaf044))


### Bug Fixes

* **accounts:** the main account's rules reach the accounts that share its settings ([ed3872b](https://github.com/aenzenith/pitwall/commit/ed3872b76a4df99825ec79f7d92ce2f62df51c74))


### Improvements

* **fuel:** Codex's fuel says that ChatGPT spends the same limits ([1b17d23](https://github.com/aenzenith/pitwall/commit/1b17d23075fbf126ab95cdaa4ae1e5f1ddedc167))

## [1.41.0](https://github.com/aenzenith/pitwall/compare/v1.40.0...v1.41.0) (2026-12-15)


### Features

* **assistant:** Delta, Pitwall's own assistant, reads and acts through Pitwall ([0c6ddb1](https://github.com/aenzenith/pitwall/commit/0c6ddb103c0821bb8bd28942434888b640a4609a))


### Bug Fixes

* **chat:** proje değişince sohbette görülen titreme düzeltildi ([d2428c4](https://github.com/aenzenith/pitwall/commit/d2428c4459f1b47b56475b21196ad57485ede558))
* **chat:** sekme değişince uzun sohbette görülen titreme düzeltildi ([ef7389b](https://github.com/aenzenith/pitwall/commit/ef7389bdcf2b241fc2390785b6c653f7992153e9))
* **mail:** a mail's tables no longer squeeze their columns and pictures ([e049f4e](https://github.com/aenzenith/pitwall/commit/e049f4e87084660235dc718dd2b4a38eddc8ce84))


### Improvements

* **voice:** voice messages were written down by Pitwall's own models alone ([cd4a7c9](https://github.com/aenzenith/pitwall/commit/cd4a7c9a029fbad8fed3960f4d6641564aeee378))

## [1.40.0](https://github.com/aenzenith/pitwall/compare/v1.39.0...v1.40.0) (2026-12-13)


### Features

* **overview:** work a turn left running shows on the road ([2579366](https://github.com/aenzenith/pitwall/commit/25793665a4e0c5424ed56174fb6436b54f662aa6))
* **sounds:** a softer sound for new mail, and sound files of your own ([eb5e545](https://github.com/aenzenith/pitwall/commit/eb5e54573f451e31a3df489938466ad86d1a09d5))


### Bug Fixes

* **terminal:** the empty box stuttered as its chat opened ([816c64c](https://github.com/aenzenith/pitwall/commit/816c64c56eacc0c2d0bc9c948e0f463804628c07))

## [1.39.0](https://github.com/aenzenith/pitwall/compare/v1.38.1...v1.39.0) (2026-12-13)


### Features

* **appearance:** the road rests where it isn't looked at ([d8e63b8](https://github.com/aenzenith/pitwall/commit/d8e63b8a05bd8e503181a72bea61c38634e23eb1))


### Improvements

* **fuel:** Codex's GPT-6.3 Astra was priced ([5169a1f](https://github.com/aenzenith/pitwall/commit/5169a1f3c6d952b02c760ccf36a5623943300ee0))
* **fuel:** the sidebar's fuel moved only on the Fuel page ([ae764fb](https://github.com/aenzenith/pitwall/commit/ae764fb6888ca6f781b24b970c4cec6f2e86b71c))


### Performance

* each small window loaded the whole app ([19a2c63](https://github.com/aenzenith/pitwall/commit/19a2c63078fecd4dc4379fef4f3273e03cd80ce9))

## [1.38.1](https://github.com/aenzenith/pitwall/compare/v1.38.0...v1.38.1) (2026-12-12)


### Bug Fixes

* **chat:** the to-end button stood over a collapsed panel's tabs ([ef70d72](https://github.com/aenzenith/pitwall/commit/ef70d72dcfe2b13240c197629b92e1a311f40d1b))

## [1.38.0](https://github.com/aenzenith/pitwall/compare/v1.37.0...v1.38.0) (2026-12-12)


### Features

* **codex:** a tab's Codex session was known without the hook ([981fb68](https://github.com/aenzenith/pitwall/commit/981fb68355550c119f67d2265b37fc65a500d3d1))
* **mail:** bulk picks, undo, unsubscribe, a digest and lists past 200 ([ac41b88](https://github.com/aenzenith/pitwall/commit/ac41b883a9b4f80a86bdc4fa8986bc1b0624e306))


### Bug Fixes

* **chat:** a chat opened on a long session showed only its last turns ([0def9e1](https://github.com/aenzenith/pitwall/commit/0def9e11f0c3b90c74338078e20c0dd6b6cf12fb))
* **chat:** a Codex chat could run in another mode than the one picked ([103f0a8](https://github.com/aenzenith/pitwall/commit/103f0a83f31a567f604b80fe2bb10d213ba1fe3a))
* **chat:** a Codex chat opened again lost its reviews' results ([30efd35](https://github.com/aenzenith/pitwall/commit/30efd356eecb38352ac716900367f7952853b1aa))
* **chat:** a queued message's × hid one the agent had already taken ([5e94f93](https://github.com/aenzenith/pitwall/commit/5e94f93b5d1ff348ef8a8adc093dcfab99bd1f64))
* **chat:** long chats stuttered while an agent wrote ([3470496](https://github.com/aenzenith/pitwall/commit/347049665dabdf5805bd4761432750c23c77668c))
* **kit:** rows behind a window's pane went blank until hovered ([cd08be5](https://github.com/aenzenith/pitwall/commit/cd08be5e22d2d8628f2fc1de5e5cdf8a40ac44a2))
* **mail:** a mail's pictures came in late ([02dc24b](https://github.com/aenzenith/pitwall/commit/02dc24b7d969814ba6ce49b6e36968c7c94c35d8))
* **sessions:** selecting a session moved the terminal panel ([5e03671](https://github.com/aenzenith/pitwall/commit/5e036719f3e4ab2bd265899f140759cf9d92914d))
* **windows:** the Files window and the terminal card stuttered as they moved ([5ae05be](https://github.com/aenzenith/pitwall/commit/5ae05be14026ec0c617e2573bad5fbd797b281b1))
* **window:** the open terminal panel squeezed the pages and moved the road ([29f5014](https://github.com/aenzenith/pitwall/commit/29f5014a09ceaf26ea0d45bc0661caac1b7e2380))


### Improvements

* **mail:** nothing between a mail's actions and its body ([068fb5a](https://github.com/aenzenith/pitwall/commit/068fb5ad15edf71a85888ec7c2f4010cafbc97f5))


### Performance

* **overview:** the road's labels kept every fade they cut short ([f77f04d](https://github.com/aenzenith/pitwall/commit/f77f04dc242bf568033acce974cd697d4c35eb9b))

## [1.37.0](https://github.com/aenzenith/pitwall/compare/v1.36.4...v1.37.0) (2026-12-11)


### Features

* **mail:** Posta, the user's mail in Pitwall ([f7e56ab](https://github.com/aenzenith/pitwall/commit/f7e56ab74c8d1c10d69d15d049efe9814e4c4ea5))

## [1.36.4](https://github.com/aenzenith/pitwall/compare/v1.36.3...v1.36.4) (2026-12-09)


### Improvements

* **chat:** many running tasks were drawn on one line in the chat ([6480a24](https://github.com/aenzenith/pitwall/commit/6480a24d7b9e1c4acef3783ab73623ab65d1dcb6))

## [1.36.3](https://github.com/aenzenith/pitwall/compare/v1.36.2...v1.36.3) (2026-12-09)


### Bug Fixes

* **chat:** a message queued behind a Claude turn survived a quit, an update and a crash ([f4ccf44](https://github.com/aenzenith/pitwall/commit/f4ccf440c1fbb6013f7964daf4ff5cb0128e3891))
* **resume:** Codex chats and tabs came back after a quit beside an untied codex ([6d9ccc0](https://github.com/aenzenith/pitwall/commit/6d9ccc0f4848b197dd1407596dd6032bb7939401))
* **terminal:** kept tabs came back with their agents' waits and Codex sessions tied ([7dfddb1](https://github.com/aenzenith/pitwall/commit/7dfddb15bb22268f1e471b22f20dedd67379bbb6))

## [1.36.2](https://github.com/aenzenith/pitwall/compare/v1.36.1...v1.36.2) (2026-12-09)


### Bug Fixes

* **chat:** a chat no longer ended with Pitwall when the sessions were kept running ([01f4bfb](https://github.com/aenzenith/pitwall/commit/01f4bfb552b90c6665b1161989754fab44f6a974))

## [1.36.1](https://github.com/aenzenith/pitwall/compare/v1.36.0...v1.36.1) (2026-12-09)


### Bug Fixes

* **chat:** a quit that kept the agents running no longer lost the chats ([53d6fc8](https://github.com/aenzenith/pitwall/commit/53d6fc8026de6b14392f477d87df458cbce6a1d7))

## [1.36.0](https://github.com/aenzenith/pitwall/compare/v1.35.11...v1.36.0) (2026-12-09)


### Features

* **terminal:** terminal tabs kept running through an update, a quit and a crash ([0c3bfc0](https://github.com/aenzenith/pitwall/commit/0c3bfc0d09815ab41c1896c4bedad35d310193f6))


### Bug Fixes

* **ci:** the dev switch's unix-only parts no longer failed clippy on Windows ([712849d](https://github.com/aenzenith/pitwall/commit/712849de8cddf61df69369764c5e0af072464abf))
* **terminal:** a holders' folder an administrator's token made no longer kept Windows terminals from opening ([b319d36](https://github.com/aenzenith/pitwall/commit/b319d363b89a8ee18383507769a031b3fe11db68))

## [1.35.11](https://github.com/aenzenith/pitwall/compare/v1.35.10...v1.35.11) (2026-12-08)


### Improvements

* **chat:** running subagents got a strip of their own and a pane to watch them in ([c8d7f3e](https://github.com/aenzenith/pitwall/commit/c8d7f3ebe03152317b33bddca50f48edadf992fd))
* **teams:** the teams moved from the sidebar into a dialog of their own ([65b2065](https://github.com/aenzenith/pitwall/commit/65b2065419bafc805fcd859b5847c7949dd26aa2))

## [1.35.10](https://github.com/aenzenith/pitwall/compare/v1.35.9...v1.35.10) (2026-12-08)


### Bug Fixes

* **chat:** the terminals' window showed text through the pinned message ([de3b9d7](https://github.com/aenzenith/pitwall/commit/de3b9d78988be7cd62bdc0d03fabff775f48e6e2))
* **clickup:** a card's task status flipped with every turn of its session ([62a9bcb](https://github.com/aenzenith/pitwall/commit/62a9bcbcd2aec2d0b0f6a6653b15e61b5e0aff82))

## [1.35.9](https://github.com/aenzenith/pitwall/compare/v1.35.8...v1.35.9) (2026-12-08)


### Bug Fixes

* **checkpoint:** a re-run kept its old red jobs and a log line could close Pitwall ([dad6d89](https://github.com/aenzenith/pitwall/commit/dad6d89d29a0cbf3a2805688e43d663f6428ad7d))
* **checkpoint:** the page stayed empty for a while after a start ([90c5933](https://github.com/aenzenith/pitwall/commit/90c5933266555d4a00e9bbe5c6d8f5de61403893))

## [1.35.8](https://github.com/aenzenith/pitwall/compare/v1.35.7...v1.35.8) (2026-12-08)


### Bug Fixes

* **terminal:** a sidebar click on the page shown left the panel open ([b0301c6](https://github.com/aenzenith/pitwall/commit/b0301c62ccc2f09c37265d2323309b2063595460))

## [1.35.7](https://github.com/aenzenith/pitwall/compare/v1.35.6...v1.35.7) (2026-12-07)


### Bug Fixes

* **laps:** opening the Laps page switched the terminal panel to another project ([c3e296d](https://github.com/aenzenith/pitwall/commit/c3e296dfe6367a7a6d9afcc7a78fd1d172e7850b))

## [1.35.6](https://github.com/aenzenith/pitwall/compare/v1.35.5...v1.35.6) (2026-12-07)


### Bug Fixes

* **chat:** the caret stayed a line below the text when the box widened ([b6603c4](https://github.com/aenzenith/pitwall/commit/b6603c47b2a3ad35acde9b469602082c6912eb43))

## [1.35.5](https://github.com/aenzenith/pitwall/compare/v1.35.4...v1.35.5) (2026-12-07)


### Bug Fixes

* **checkpoint:** a gate's double click let its lane go and closed its call ([e75b00f](https://github.com/aenzenith/pitwall/commit/e75b00fe8c322fd402cdc04fe917c1c2b3542b3c))

## [1.35.4](https://github.com/aenzenith/pitwall/compare/v1.35.3...v1.35.4) (2026-12-07)


### Bug Fixes

* **checkpoint:** a red gate's click opened nothing and the page listed by name ([e3f370d](https://github.com/aenzenith/pitwall/commit/e3f370d36c2070fcf6ec69e557b937b2baf77571))

## [1.35.3](https://github.com/aenzenith/pitwall/compare/v1.35.2...v1.35.3) (2026-12-07)


### Bug Fixes

* **overview:** the call's answer seemed to move under the pointer ([277c9ca](https://github.com/aenzenith/pitwall/commit/277c9cae6288effb95616bd3aa1333a33d6dfb3b))

## [1.35.2](https://github.com/aenzenith/pitwall/compare/v1.35.1...v1.35.2) (2026-12-07)


### Improvements

* **checkpoint:** a green gate leaves the road once clicked ([04d8ead](https://github.com/aenzenith/pitwall/commit/04d8ead41464fa59c5b2b43ca72a341230b06ca7))

## [1.35.1](https://github.com/aenzenith/pitwall/compare/v1.35.0...v1.35.1) (2026-12-07)


### Bug Fixes

* **checkpoint:** GitHub's own runs passed for CI and long runs overflowed ([6e30a1d](https://github.com/aenzenith/pitwall/commit/6e30a1dd407f09f7a5cd0c0201cf5aacf3a49d7b))
* **checkpoint:** Settings left out Bitbucket's user scope ([c71e836](https://github.com/aenzenith/pitwall/commit/c71e836161e01601ebf393cf6e7ac6bea8069fb7))

## [1.35.0](https://github.com/aenzenith/pitwall/compare/v1.34.4...v1.35.0) (2026-12-07)


### Features

* **checkpoint:** pull requests and CI from Bitbucket and GitHub ([b0fcd66](https://github.com/aenzenith/pitwall/commit/b0fcd664b806afb89185369e188ebf0286ace438))


### Bug Fixes

* **notifications:** a click on a notification opened the editor ([42783bb](https://github.com/aenzenith/pitwall/commit/42783bb6ad617cc0a64b60a89f7937394eb57f94))

## [1.34.4](https://github.com/aenzenith/pitwall/compare/v1.34.3...v1.34.4) (2026-12-06)


### Bug Fixes

* **chat:** a new Codex chat went back to Ask first, not the mode picked ([0910f76](https://github.com/aenzenith/pitwall/commit/0910f76605943c5fd8d0da77d623d2c91799a654))
* **sessions:** a closed Codex chat showed as running somewhere unknown ([7aaa26d](https://github.com/aenzenith/pitwall/commit/7aaa26dd143213c803c74844f1de7bec0dc3cba0))

## [1.34.3](https://github.com/aenzenith/pitwall/compare/v1.34.2...v1.34.3) (2026-12-06)


### Bug Fixes

* **chat:** a Codex chat was named with its first message, not a title ([50d305d](https://github.com/aenzenith/pitwall/commit/50d305d256a97bd99d40c991e3af640cbaed4e4e))

## [1.34.2](https://github.com/aenzenith/pitwall/compare/v1.34.1...v1.34.2) (2026-12-06)


### Bug Fixes

* **chat:** a Codex chat in a Git repository kept no name from its first message ([6c4a984](https://github.com/aenzenith/pitwall/commit/6c4a984451a96a8d3b60d1225ec2f0c6f7d90f01))
* **fuel:** an account not in use lost its fuel as "Sign-in expired" ([03bc791](https://github.com/aenzenith/pitwall/commit/03bc7910a5d4054b1a71c5026a3826277c3d6ce1))

## [1.34.1](https://github.com/aenzenith/pitwall/compare/v1.34.0...v1.34.1) (2026-12-06)


### Bug Fixes

* **calendar:** quiet ended in one meeting left a meeting that began meanwhile loud ([1b77090](https://github.com/aenzenith/pitwall/commit/1b770909527f81f941ee70edcc32646b45ef879e))
* **chat:** a chat found none of the radio's /pitwall: skills ([1f7e7c4](https://github.com/aenzenith/pitwall/commit/1f7e7c4a0be322f24cf5681a76b1cd60aa503ad4))
* **chat:** a Codex chat's "for this session" kept a lasting rule, and a read-only one came back writable ([a6f7c2d](https://github.com/aenzenith/pitwall/commit/a6f7c2d0d3c67caf4156d8b2fdacbab01d741418))


### Improvements

* **fuel:** the day's tokens were drawn beside yesterday's ([4bab484](https://github.com/aenzenith/pitwall/commit/4bab4849c8f4eea0cceaa58c8e347f73dd12dbb4))

## [1.34.0](https://github.com/aenzenith/pitwall/compare/v1.33.0...v1.34.0) (2026-12-06)


### Features

* **chat:** a diff line clicked in a chat opened the Files window at that line ([df76955](https://github.com/aenzenith/pitwall/commit/df7695532bb0f7ebe253e20aed1168cb4c11f4cc))
* **radio:** Claude Code took Pitwall's skills over the team radio ([4bc7051](https://github.com/aenzenith/pitwall/commit/4bc70517f9cdb84122b155f792e02c4ea6c7ed07))


### Bug Fixes

* **chat:** a Codex chat was named from its first message and kept its plan in the chat ([1e73484](https://github.com/aenzenith/pitwall/commit/1e734841c930978ec404b4a5f016520bd483403c))
* **chat:** a usage limit reached was shown in one error card, not two ([82b59eb](https://github.com/aenzenith/pitwall/commit/82b59eb4c30fa3d8a11639aa70cb355c45473eaf))
* **terminal:** a Codex chat's Copy session ID showed Codex's icon and its thread's id ([dbc99c0](https://github.com/aenzenith/pitwall/commit/dbc99c021b924025e8e3f8548e834e894b4bfe7e))


### Improvements

* **board:** the Board page opened on the project the terminal panel showed ([c5f385f](https://github.com/aenzenith/pitwall/commit/c5f385f9437c4fdb9d86c8165cf57ba032bec840))
* **overview:** a meeting opened with a double click, and its Join became the kit's ([64754e2](https://github.com/aenzenith/pitwall/commit/64754e2dacf9f4235aed254e65e8ae5e47dd9b52))

## [1.33.0](https://github.com/aenzenith/pitwall/compare/v1.32.1...v1.33.0) (2026-12-06)


### Features

* **calendar:** the Overview got upcoming meetings, joined in one click ([b9e09ee](https://github.com/aenzenith/pitwall/commit/b9e09ee7130d1c165222f4d0cfe0c4c6884d60ed))
* **chat:** a chat could talk to Codex as well as Claude ([9533040](https://github.com/aenzenith/pitwall/commit/95330403baac94ed82c991249e22f6d83900be11))
* **graphics:** Pitwall got a lighter Performance look ([ea0de67](https://github.com/aenzenith/pitwall/commit/ea0de67aa3630808de649da65eeb06f0c1c2d69b))
* **overview:** the horizon became a ruler that reads any hour ([a54da6e](https://github.com/aenzenith/pitwall/commit/a54da6ef87a27fa6973f31ce9d277589d2e2f613))


### Bug Fixes

* **accounts:** another account's Claude asked before every memory write ([d012885](https://github.com/aenzenith/pitwall/commit/d0128858f1d67794b85c0da5798bed49bf6e68b6))
* **chat:** a turn with a step auto mode couldn't check showed as failed ([9a2342b](https://github.com/aenzenith/pitwall/commit/9a2342ba2bdcbe7d3571b6521c14c2611487fe90))
* **codex:** a read-only session could write once it was opened again ([19f7caa](https://github.com/aenzenith/pitwall/commit/19f7caabc8bba8091d5d97b1fa0c7602e8056be0))
* **laps:** a background Codex run in an untrusted folder read nothing ([d516b85](https://github.com/aenzenith/pitwall/commit/d516b8560387a0a55243abf203f921a415eec7af))
* **overview:** a card opened in review left its session's turn unseen ([4172472](https://github.com/aenzenith/pitwall/commit/4172472a54e7999904e1c5249299c17d3ab6b1e3))
* **terminal:** a card's images left Claude waiting at a folder trust question ([6a07317](https://github.com/aenzenith/pitwall/commit/6a07317137d577af4c3f61c8bc878e01c149833a))


### Improvements

* **board:** the board's filters got a row of their own under its title ([e354105](https://github.com/aenzenith/pitwall/commit/e3541059c98761f23f48db04f51bb1097db24c54))

## [1.32.1](https://github.com/aenzenith/pitwall/compare/v1.32.0...v1.32.1) (2026-12-05)


### Bug Fixes

* **files:** a renamed or trashed open folder left its old listing behind ([0fafa43](https://github.com/aenzenith/pitwall/commit/0fafa4371cebdaf73d1ee8fbbeb4becc8f16a561))
* **servers:** Open in browser passed over the port a {port} command was given ([eed7be6](https://github.com/aenzenith/pitwall/commit/eed7be6d065919e581500c4533c32eea82ad967b))

## [1.32.0](https://github.com/aenzenith/pitwall/compare/v1.31.0...v1.32.0) (2026-12-04)


### Features

* **chat:** a chat was carried on from the phone, and its plugins were managed in it ([9285e67](https://github.com/aenzenith/pitwall/commit/9285e670215b84fd06e58e248cd22a824fea6d78))
* **files:** files were edited and saved in the Files window ([96fbde7](https://github.com/aenzenith/pitwall/commit/96fbde7d323e318aefec3e7f95e9b477c9ca1fb8))
* **overview:** a finished session opened in a call, read and answered there ([0d2dfc5](https://github.com/aenzenith/pitwall/commit/0d2dfc5e0ce8f9087c7d6b4fbba2535bce27c4b6))
* **overview:** the projects folder drove on a lane of its own ([2cc5057](https://github.com/aenzenith/pitwall/commit/2cc50575c0bf80c674517cd735ac85b3c05dc082))
* **radio:** an agent closed cards in review when asked, several at once ([12df1d3](https://github.com/aenzenith/pitwall/commit/12df1d3e1f6c92c5d9f3c3509c40fbe98df06130))
* **servers:** a project's dev server ran a command line of its own ([62b7146](https://github.com/aenzenith/pitwall/commit/62b71460ee33fbe4e65b6a4687c6b82d58d8ab28))
* **voice:** voice messages were written down by macOS Dictation on a Mac ([d17177a](https://github.com/aenzenith/pitwall/commit/d17177a33d519c9a0d7783f4013c1d1627163986))

## [1.31.0](https://github.com/aenzenith/pitwall/compare/v1.30.0...v1.31.0) (2026-12-03)


### Features

* **board:** cards came from ClickUp and wrote their status back ([79f685c](https://github.com/aenzenith/pitwall/commit/79f685c8570993bb7a14ce0eecf4aa3b53d1d582))
* **terminal:** a chat's or Claude tab's session moved to another account ([edaa7e9](https://github.com/aenzenith/pitwall/commit/edaa7e908fb471283b7d4c621581898bff94b73d))
* **terminal:** the projects folder opened tabs and took laps as a place of its own ([c7f3bab](https://github.com/aenzenith/pitwall/commit/c7f3bab9eaf6f6bba6a0a008f852f0ad80d8863e))

## [1.30.0](https://github.com/aenzenith/pitwall/compare/v1.29.2...v1.30.0) (2026-12-02)


### Features

* **radio:** agents opened tabs with any account and waited for them ([34d263a](https://github.com/aenzenith/pitwall/commit/34d263a4bdcd891eb5ab1119d7f2e17473881445))


### Bug Fixes

* **window:** the window and its chats no longer swelled over a long day ([4af1683](https://github.com/aenzenith/pitwall/commit/4af16836e5dc74ab6c9c41aef1f94450b4fe3c20))


### Improvements

* **settings:** updates got a home at the foot of Settings ([97d1167](https://github.com/aenzenith/pitwall/commit/97d116767615c4eb4dcebb6f9acda22242502181))


### Performance

* **chat:** a chat's buffer held its frames as JSON text ([5ac6549](https://github.com/aenzenith/pitwall/commit/5ac6549cc448457715238fdf676b01378b12450d))

## [1.29.2](https://github.com/aenzenith/pitwall/compare/v1.29.1...v1.29.2) (2026-12-02)


### Improvements

* **radio:** the tools' list got an All switch ([8f0f7a1](https://github.com/aenzenith/pitwall/commit/8f0f7a11b4d3bfdd9849a4b8d781091cf99907c1))

## [1.29.1](https://github.com/aenzenith/pitwall/compare/v1.29.0...v1.29.1) (2026-12-01)


### Styles

* **setup:** the first run took the HUD kit's look over the night road ([329efd1](https://github.com/aenzenith/pitwall/commit/329efd14ce2149c3923e56459e3e92514bf88f4a))

## [1.29.0](https://github.com/aenzenith/pitwall/compare/v1.28.0...v1.29.0) (2026-12-01)


### Features

* **lists:** every list's bar showed the agent alone, with the dev server's light beside it ([330aef1](https://github.com/aenzenith/pitwall/commit/330aef1cc3da2ee8523e8753ba71ce637adfc614))
* **terminal:** idle Claude and Codex sessions rested to free memory ([c9a3e6c](https://github.com/aenzenith/pitwall/commit/c9a3e6c542ce99c2eb0bc2bce73c72bef4c28968))


### Bug Fixes

* **fuel:** fuel gauges slid over the side panels when the agent changed ([a65e16a](https://github.com/aenzenith/pitwall/commit/a65e16a271aa9ddb24c75fd721afa77d9f373c36))
* **popover:** the menu bar panel's cut corners showed a dark patch over the desktop ([6bd0cde](https://github.com/aenzenith/pitwall/commit/6bd0cded0395e3ceb2187c56d98e5b561879a01c))
* **popover:** the top project in the menu bar panel was cut off ([7534309](https://github.com/aenzenith/pitwall/commit/7534309354f18900ac449bb55f02ce7e9d8c803d))


### Improvements

* **terminal:** a tab's right-click opened Pitwall's own menu, with its session's ID to copy ([e48f671](https://github.com/aenzenith/pitwall/commit/e48f671fef300fb0a644bee43edaf5a5dc9e0ad0))


### Performance

* **terminal:** tabs out of sight slept and used far less memory ([7133c4d](https://github.com/aenzenith/pitwall/commit/7133c4da499b5f61ab1d1a45c8dfefdc758bdfe6))

## [1.28.0](https://github.com/aenzenith/pitwall/compare/v1.27.1...v1.28.0) (2026-11-30)


### Features

* **chat:** a queued message could be double-clicked and edited before it went ([7f2825a](https://github.com/aenzenith/pitwall/commit/7f2825a422c7392f1b47213e58b7d0024b7786e8))
* **fuel:** the Fuel page showed today's tokens and cost by model, project and hour ([21b44d1](https://github.com/aenzenith/pitwall/commit/21b44d1b55ca87955656f1388b7c380698e41c5f))
* **laps:** a lap waiting on Claude's question could be answered from the Overview ([b61ac2b](https://github.com/aenzenith/pitwall/commit/b61ac2bfc3b58e23b248b6834326e52ad2b639cc))
* **window:** every page, panel and dialog took the night road's HUD look ([0d3326e](https://github.com/aenzenith/pitwall/commit/0d3326e462cd519a7770b433a72f76bc917c67de))
* **window:** the window moved onto a night road under glass, and the Overview took the Track page's place ([0698dc1](https://github.com/aenzenith/pitwall/commit/0698dc146b7fe387dd1604a61048a91dc1e8c0ec))


### Bug Fixes

* **chat:** the status line's shimmer leapt each time a turn's words changed ([c83c964](https://github.com/aenzenith/pitwall/commit/c83c96476fdee67fe2004c74a5317b4ab78f212e))
* **sessions:** looking at one session marked the project's other sessions seen ([c207acc](https://github.com/aenzenith/pitwall/commit/c207acc3e80e7f2c44e892a496615bde05a541a0))
* **terminal:** tabs that didn't fit a narrow row were cut off, where they now narrow and then scroll ([50be4ef](https://github.com/aenzenith/pitwall/commit/50be4efd04c8e343db4b53c20b3c6cdd372a773a))


### Performance

* **window:** the main window drew at the screen's own rate, 120 Hz on ProMotion ([f994b78](https://github.com/aenzenith/pitwall/commit/f994b787ebfbaf0595a264a9265633b71936be6f))

## [1.27.1](https://github.com/aenzenith/pitwall/compare/v1.27.0...v1.27.1) (2026-11-26)


### Bug Fixes

* **chat:** an answer the user interrupted ended without an error under it ([479b72b](https://github.com/aenzenith/pitwall/commit/479b72bc8e4f6902390b509da4fc65f33bcff30b))
* **terminal:** a click in the recent tabs list opened its tab, not what stood behind it ([0e1c64d](https://github.com/aenzenith/pitwall/commit/0e1c64d6d16fe9b5ad71f02998310bb12213faa5))
* **terminals:** the terminals' window on Windows wore Pitwall's own title bar instead of two stacked bars ([d037c54](https://github.com/aenzenith/pitwall/commit/d037c5492a7e31df78020f76c1b29e06b465841d))

## [1.27.0](https://github.com/aenzenith/pitwall/compare/v1.26.0...v1.27.0) (2026-11-26)


### Features

* **radio:** a session opened, messaged, woke and closed the project's terminal tabs over the team radio ([53cf143](https://github.com/aenzenith/pitwall/commit/53cf1433266ea31d37b19ef617ca2d7adf616923))
* **terminal:** one message went to several picked tabs at once, skipping those that couldn't take it ([3d64f6c](https://github.com/aenzenith/pitwall/commit/3d64f6c62d50a80a92e0a67fa7546b762b29a5eb))
* **terminal:** tabs were pinned from their menu and ⌃⇥ went back to the tabs last looked at ([c84e65a](https://github.com/aenzenith/pitwall/commit/c84e65a019134b17a21b86b0df897cfefb2c971a))
* **terminal:** the empty panel's box became the chat's own and took images for Claude and Codex ([84f43e2](https://github.com/aenzenith/pitwall/commit/84f43e27cb337b4d668cb11e08303a02ad56c408))


### Bug Fixes

* **files:** the Files window read Git's changes again as it opened, and followed them while it stayed open ([eb7d86a](https://github.com/aenzenith/pitwall/commit/eb7d86ae85209720e43af71820115b44ffff6a2c))


### Improvements

* **chat:** an approved plan went on in auto mode ([6b3cbe1](https://github.com/aenzenith/pitwall/commit/6b3cbe1e4fb750dd4bbddb3f8b8b9227f16c0a96))
* **terminal:** a tab's name showed in Pitwall's own tooltip, above the row or below it ([bc1ea43](https://github.com/aenzenith/pitwall/commit/bc1ea439cb3e24a798b6498010e3c7efb7c92d71))

## [1.26.0](https://github.com/aenzenith/pitwall/compare/v1.25.4...v1.26.0) (2026-11-24)


### Features

* **board:** a card opened like a page, its note written in live Markdown ([3e3fc01](https://github.com/aenzenith/pitwall/commit/3e3fc0140b24efb231c4ea6fe59443adc406dbb0))
* **picker:** the project picker searched its projects by name ([8b2f4c1](https://github.com/aenzenith/pitwall/commit/8b2f4c1ce2d1d0aa15a6f3c20fa7be9721dbb013))
* **terminal:** the project column showed each project's Git state and fetched its remote ([c44b79c](https://github.com/aenzenith/pitwall/commit/c44b79cba439d7dc84842fbbbbb783a5a1fd0586))

## [1.25.4](https://github.com/aenzenith/pitwall/compare/v1.25.3...v1.25.4) (2026-11-21)


### Bug Fixes

* **windows:** the terminals ran on the ConPTY bundled with the app ([5960149](https://github.com/aenzenith/pitwall/commit/59601498a1d25f57d3aa1538940a583c76280f33))

## [1.25.3](https://github.com/aenzenith/pitwall/compare/v1.25.2...v1.25.3) (2026-11-21)


### Bug Fixes

* **windows:** the chat and commands found programs on a new terminal's PATH ([bc88ab6](https://github.com/aenzenith/pitwall/commit/bc88ab65339f7f419fa77d86f98f8b9abef0f028))

## [1.25.2](https://github.com/aenzenith/pitwall/compare/v1.25.1...v1.25.2) (2026-11-21)


### Bug Fixes

* **macos:** the Mac release linked clang's runtime for whisper.cpp's version checks ([8db5bd9](https://github.com/aenzenith/pitwall/commit/8db5bd9c9978bdb54e3923d78cf9e8755a06c4e4))

## [1.25.1](https://github.com/aenzenith/pitwall/compare/v1.25.0...v1.25.1) (2026-11-21)


### Bug Fixes

* **terminal:** Windows 10 terminals counted SI and SO as their ConPTY does ([b3023f8](https://github.com/aenzenith/pitwall/commit/b3023f854f6d64c7916e0cfd9a6478b6b58fcb0a))

## [1.25.0](https://github.com/aenzenith/pitwall/compare/v1.24.0...v1.25.0) (2026-11-20)


### Features

* **chat:** voice messages in the chat were written down on this Mac ([1d905c1](https://github.com/aenzenith/pitwall/commit/1d905c1bbb8e68fadba3e88b367fc974e2905efb))
* **laps:** jobs on the Laps page got a right-click menu ([838ea2a](https://github.com/aenzenith/pitwall/commit/838ea2ab581ed09b07e5609b36574281297e7a46))
* **terminal:** the terminal panel got a project column on its left ([43c6a0a](https://github.com/aenzenith/pitwall/commit/43c6a0ac9b167a2dcb6e41e2c17cb2ca040177b6))

## [1.24.0](https://github.com/aenzenith/pitwall/compare/v1.23.0...v1.24.0) (2026-11-19)


### Features

* **radio:** agents tidied the board and planned laps over the radio ([e791752](https://github.com/aenzenith/pitwall/commit/e791752c6b08e2495a93cf0de10ca44e3f6224ca))


### Improvements

* **fuel:** Codex's GPT-6.2 Sol and Astra were priced ([2350223](https://github.com/aenzenith/pitwall/commit/23502234328925f1079245f47fd05ccf720989ae))

## [1.23.0](https://github.com/aenzenith/pitwall/compare/v1.22.0...v1.23.0) (2026-11-18)


### Features

* **chat:** a Claude tab could be a chat Pitwall drew itself ([49b8c37](https://github.com/aenzenith/pitwall/commit/49b8c3791d70266d4612b1a196f36217c87ea036))
* **files:** the Files window could stay up at a click outside ([5fac51d](https://github.com/aenzenith/pitwall/commit/5fac51dbd0f6f045bbb3a537e55a0fe42f1ab33f))
* **files:** the Files window's search looked inside the files too ([188dfd3](https://github.com/aenzenith/pitwall/commit/188dfd394da5ad017ce2cbeb634d9305e2eecdc8))
* **output:** the server's tab showed only while the server ran ([9acb756](https://github.com/aenzenith/pitwall/commit/9acb7562dbd64b6a1dce9853278092bf23f9b2e3))
* **settings:** a Terminal tab chose what the panel's clicks did ([0795a45](https://github.com/aenzenith/pitwall/commit/0795a45c142ae9372f5cd4b4740d0d1e5fd5e3b1))
* **terminal:** ⌘T took the keyboard to the terminal panel ([817ae0a](https://github.com/aenzenith/pitwall/commit/817ae0adfd4fbc5f2206445776a037b65cb8f120))
* **terminal:** the empty panel started a tab with its first words ([1086dfd](https://github.com/aenzenith/pitwall/commit/1086dfddafd4b30e1bf285d2fef77b424cfd6557))
* **terminal:** the terminal panel could float or take a window ([d452b2f](https://github.com/aenzenith/pitwall/commit/d452b2fc0559014d5baa104103be659710593fda))
* **track:** a working session's subagents circled its light ([13fb145](https://github.com/aenzenith/pitwall/commit/13fb1454f82806d8199379ca589965878362f327))


### Bug Fixes

* **panes:** a pane let go at another's edge went where its preview said ([24ddd85](https://github.com/aenzenith/pitwall/commit/24ddd856a47ca41d47e19532f3cf5b666e89d2d6))


### Performance

* **chat:** a chat's tab drew its latest turns first, its shimmer on the compositor ([bb96b53](https://github.com/aenzenith/pitwall/commit/bb96b53649bf37a279150bc3c35b27b25a65c9fb))
* **chat:** a streaming answer drew only the block being written again ([4b19e1c](https://github.com/aenzenith/pitwall/commit/4b19e1c355f2285de740e40444b4de0bdcbc52c2))
* **chat:** an idle chat rested until the next message ([9547e9b](https://github.com/aenzenith/pitwall/commit/9547e9b008432d5ee8ba53f66793c6bcf6d366aa))
* **claude:** each session's project was found once a scan ([4766025](https://github.com/aenzenith/pitwall/commit/47660253602da9c0b6a40ab8f779e2a8314001e7))
* **core:** a pass over tabs or cards read the process table once ([d0a83d4](https://github.com/aenzenith/pitwall/commit/d0a83d45154ad5038f989986d015a8b3804af847))
* **notify:** only the newest dev notifications were kept ([a29a1e9](https://github.com/aenzenith/pitwall/commit/a29a1e95f6f33af8f1881bc971c7b2d676616dc0))
* **sessions:** the Sessions feed rested while the window was minimized ([e287e3f](https://github.com/aenzenith/pitwall/commit/e287e3fa72b8b197363a70aeb0d8e93332a3a9c8))
* **terminal:** a hidden tab's output came in batches ([acbea20](https://github.com/aenzenith/pitwall/commit/acbea20383e628c2ae5b3246cbb10edc536dc573))
* **windows:** a minimized window's page was told it was out of sight ([faa6d97](https://github.com/aenzenith/pitwall/commit/faa6d97a2898cd997bddc40928fff62b9ebf30a3))

## [1.22.0](https://github.com/aenzenith/pitwall/compare/v1.21.3...v1.22.0) (2026-11-12)


### Features

* **notifications:** a long turn's notice could come after 10, 20, 30 or 60 minutes ([efba6dd](https://github.com/aenzenith/pitwall/commit/efba6dd8a90a06c2dfc957fb491762ae5be275a1))
* **settings:** Claude's hook row told when its last event came ([02d19dc](https://github.com/aenzenith/pitwall/commit/02d19dc447f33b727766e290dbd286806d02bc01))
* **today:** the days could be saved as a CSV file ([2cabe19](https://github.com/aenzenith/pitwall/commit/2cabe19183411b05f9af94ee4c09394efbb5a471))
* **update:** a ready update was told of once and offered in the tray ([fe80675](https://github.com/aenzenith/pitwall/commit/fe8067535aca6f480566f900d9b4250d7f3dd194))


### Bug Fixes

* **hooks:** a hook's events piled up while Pitwall stayed closed ([2c8aac3](https://github.com/aenzenith/pitwall/commit/2c8aac3e806b5da673b2c89a8f1cf2aed5b4c9d6))
* **storage:** a power cut could leave a saved file full of NULs ([e7c0c05](https://github.com/aenzenith/pitwall/commit/e7c0c05b28f85b44c772b555b52c4a642faaf0e8))
* **windows:** an uninstall left Pitwall's hooks behind ([24ee580](https://github.com/aenzenith/pitwall/commit/24ee58069bd0023e72dbb68ff201759d3dfaaa62))

## [1.21.3](https://github.com/aenzenith/pitwall/compare/v1.21.2...v1.21.3) (2026-11-11)


### Bug Fixes

* **fuel:** Claude Fable 5.2's tokens had no cost ([0ed5124](https://github.com/aenzenith/pitwall/commit/0ed5124cdb808e6355d0fa926fd3e7ef6a1c3bff))

## [1.21.2](https://github.com/aenzenith/pitwall/compare/v1.21.1...v1.21.2) (2026-11-10)


### Bug Fixes

* **accounts:** a Claude account's sign-in ran out unseen ([83155ae](https://github.com/aenzenith/pitwall/commit/83155ae6f743b9d5f5f27ac13cbef95bd06f91b3))
* **accounts:** an account sync could lose the server it replaced ([b849a47](https://github.com/aenzenith/pitwall/commit/b849a47a9b58e8bf695a0c261bd9545bdc48f2a2))
* **claude:** a permission Claude Code turned down unasked was told as a wait ([62e1189](https://github.com/aenzenith/pitwall/commit/62e11892c14c615c3c331a68122a5e9e6f5637ea))
* **laps:** the sidebar's dot blinked while a job ran ([675a73c](https://github.com/aenzenith/pitwall/commit/675a73c6f82f9abdf207dd19e51cc1055cc13e96))

## [1.21.1](https://github.com/aenzenith/pitwall/compare/v1.21.0...v1.21.1) (2026-11-08)


### Bug Fixes

* **claude:** a tab looked at lost its dot while another session asked ([13aa5ca](https://github.com/aenzenith/pitwall/commit/13aa5ca063be1e14eedacbf86f5d9df0c02c1943))

## [1.21.0](https://github.com/aenzenith/pitwall/compare/v1.20.0...v1.21.0) (2026-11-06)


### Features

* **laps:** jobs could run on a schedule while Pitwall was open ([4053609](https://github.com/aenzenith/pitwall/commit/4053609637f54c11a89d5b5c9e327f5019063bda))
* **list:** Needs attention went back to All projects once it emptied ([e540129](https://github.com/aenzenith/pitwall/commit/e5401296298b45bad4d966740f544f5d60cd07dc))
* **open:** a list filtered away from the project went to All projects ([ee75ba9](https://github.com/aenzenith/pitwall/commit/ee75ba9b6d76cbcd56cb036f1426d5959cb191f8))
* **terminal:** terminals could be searched with ⌘F ([8d67db1](https://github.com/aenzenith/pitwall/commit/8d67db174939630951391879af512d488242b093))

## [1.20.0](https://github.com/aenzenith/pitwall/compare/v1.19.0...v1.20.0) (2026-11-03)


### Features

* **agents:** Claude could be turned off too ([cb6dbd6](https://github.com/aenzenith/pitwall/commit/cb6dbd6c78d0e23b15347f8896b96a399d8d9776))
* **agents:** Codex was brought level with Claude ([47bc36c](https://github.com/aenzenith/pitwall/commit/47bc36cfe1cf6fc2a8b5d866e757c17fdbc3f6a5))
* **agents:** Codex was followed beside Claude ([f08f2f2](https://github.com/aenzenith/pitwall/commit/f08f2f242711fea83765afb3849d0dc7ef532050))
* **fuel:** the pace strip followed the week without a session ([23e8928](https://github.com/aenzenith/pitwall/commit/23e8928a7d5db6daf9879f3a61e29da277c9891a))
* **terminal:** a double-click on the panel's handle took it to full height ([d631d21](https://github.com/aenzenith/pitwall/commit/d631d21c02f6bd3d6f03efe12839b451e9442ca3))


### Bug Fixes

* **commands:** running a command left the panel as it was ([03273ca](https://github.com/aenzenith/pitwall/commit/03273cac6988c054785c64735e22249bcef43493))
* **hooks:** events written a moment apart were read in their order ([752ec13](https://github.com/aenzenith/pitwall/commit/752ec13a347089b4eda84a0dc4796ff50699ff90))
* **terminal:** another page taken from the sidebar folded the open panel ([f2101e5](https://github.com/aenzenith/pitwall/commit/f2101e53b147f936b814808128512fcae3c7f506))

## [1.19.0](https://github.com/aenzenith/pitwall/compare/v1.18.3...v1.19.0) (2026-10-31)


### Features

* **open:** a project opened on its terminal is selected on the page too ([26527da](https://github.com/aenzenith/pitwall/commit/26527da561eed15833808bffc4e1936694babb56))
* **radio:** the team radio came to Windows ([f2410e7](https://github.com/aenzenith/pitwall/commit/f2410e7bddeb0bf6fb0d7a3526f43e2949ea6a58)), closes [#30](https://github.com/aenzenith/pitwall/issues/30)

## [1.18.3](https://github.com/aenzenith/pitwall/compare/v1.18.2...v1.18.3) (2026-10-31)


### Bug Fixes

* **fuel:** the week leads when Claude reports no 5-hour session ([a40e731](https://github.com/aenzenith/pitwall/commit/a40e731ecaeeea9f43a3bf1e55d332dd8aa05288))

## [1.18.2](https://github.com/aenzenith/pitwall/compare/v1.18.1...v1.18.2) (2026-10-27)


### Bug Fixes

* **extension:** the extension page opened in the browser when VS Code wasn't installed ([46a857a](https://github.com/aenzenith/pitwall/commit/46a857a70900cb8f378e840de02c2692819a4bae))
* **macos:** Login Items showed Pitwall by its name, not the certificate's owner ([c00b315](https://github.com/aenzenith/pitwall/commit/c00b31523edc1835ce98a584e1ccd8dc4adcf496))
* **shortcuts:** the quick switcher started on ⌃⌥P on a Mac, not ⌥⇧P ([f9350c9](https://github.com/aenzenith/pitwall/commit/f9350c94378f392a7a385f22dbd22e08adf728fb))
* **sounds:** a server coming up played no sound until one was picked ([e36d31d](https://github.com/aenzenith/pitwall/commit/e36d31dd0130c7b3021802acc1737c8a9bef41dc))
* **terminal:** a middle click on a pane's head didn't close its terminal as on a tab ([4c02325](https://github.com/aenzenith/pitwall/commit/4c023251b2ca836bfbda34e57fcce6b7f609c46a))

## [1.18.1](https://github.com/aenzenith/pitwall/compare/v1.18.0...v1.18.1) (2026-10-27)


### Bug Fixes

* **terminal:** the last two panes stay when a terminal closes or leaves them ([70a8813](https://github.com/aenzenith/pitwall/commit/70a881350e72e830e8a47be6cc0389ba960c6c44))

## [1.18.0](https://github.com/aenzenith/pitwall/compare/v1.17.0...v1.18.0) (2026-10-27)


### Features

* **accounts:** switch between Claude accounts from the Fuel page ([9b79c86](https://github.com/aenzenith/pitwall/commit/9b79c8630e6662ebfd7af7e6d68fb85095bd9762))

## [1.17.0](https://github.com/aenzenith/pitwall/compare/v1.16.0...v1.17.0) (2026-10-25)


### Features

* **terminal:** on Windows a new tab opens the shell picked, or as administrator ([a713d69](https://github.com/aenzenith/pitwall/commit/a713d693c99a01444df07d36724ce721c974c18b))
* **terminal:** the panel lays its terminals out in panes ([8887aec](https://github.com/aenzenith/pitwall/commit/8887aec5bbce83e71b2fab7a4fbd15871ee18433))
* **window:** ⌘W closes a tab at a time, then its panel or Files window ([29a102f](https://github.com/aenzenith/pitwall/commit/29a102f6bb699f76398dc63b3b7505b5237aa64f))


### Bug Fixes

* **backup:** an import offers projects without a star ([d3e5a76](https://github.com/aenzenith/pitwall/commit/d3e5a76b1db1f41c6c1df22756e36a4bd1300636))
* **claude:** a past session is opened once, and again once it ended ([7ba8d56](https://github.com/aenzenith/pitwall/commit/7ba8d5619e2df9c2a972c56d1eb60f74d554e568))
* **claude:** opening a session never hides another's open question ([d1c8d42](https://github.com/aenzenith/pitwall/commit/d1c8d42da7548223a8b03dfff0c0a63ed857b85b))
* **files:** Open in editor opens the file shown, names keep their letters ([81597f1](https://github.com/aenzenith/pitwall/commit/81597f130106e00f1a47ec2d35e87aa58ae1575c))
* **fuel:** the 90 % alert comes once a window ([bc423da](https://github.com/aenzenith/pitwall/commit/bc423da4f5b32b0d18f182344f8cb8322f193347))
* **servers:** the address, a busy port and an error follow the server ([9c90c11](https://github.com/aenzenith/pitwall/commit/9c90c1130594bca504442a5f9f4b9720dbb1bd37))
* **terminal:** a Claude tab keeps its session's whole name ([285d575](https://github.com/aenzenith/pitwall/commit/285d5750be31c84c8e925d8e17e6e77f80c9cac1))
* **terminal:** a dragged tab hands the keyboard back, and panes stay right ([b162e67](https://github.com/aenzenith/pitwall/commit/b162e671d3e98c6fda09a850626c86dbe904e4ba))


### Performance

* **terminal:** output reaches the window in batches ([c759e79](https://github.com/aenzenith/pitwall/commit/c759e79535b2acd1037dd23e3adb34dfeebf4e46))
* **ui:** hidden output, animations and big files cost less ([01e56ec](https://github.com/aenzenith/pitwall/commit/01e56ec975a6a67febfd05b12d10ee6f3dd8c0f6))

## [1.16.0](https://github.com/aenzenith/pitwall/compare/v1.15.0...v1.16.0) (2026-10-22)


### Features

* **terminal:** a web address in a terminal opens in the browser on ⌘-click ([02b53e8](https://github.com/aenzenith/pitwall/commit/02b53e8ce37b2ad057551f4c3b55bdae3c6c0dad))

## [1.15.0](https://github.com/aenzenith/pitwall/compare/v1.14.0...v1.15.0) (2026-10-22)


### Features

* **terminal:** the panel's project picker lists the favourites and open projects, or every one ([6a2c563](https://github.com/aenzenith/pitwall/commit/6a2c563ff8b65897210e8b19696abf828c764a4f))


### Bug Fixes

* **terminal:** History lists a Claude session from its start, before its log is written ([2c3191b](https://github.com/aenzenith/pitwall/commit/2c3191b3f7882ccbe1247d9c066956aad57c89a6))

## [1.14.0](https://github.com/aenzenith/pitwall/compare/v1.13.0...v1.14.0) (2026-10-22)


### Features

* **popover:** the menu bar's window lists the favourites and running projects, or every one ([c147ea9](https://github.com/aenzenith/pitwall/commit/c147ea98b5b6e6eb19e6414f2b871a7e032c3df8))
* **projects:** a project stays listed without its star, and the list shows all or the favourites and open ones ([d2b254a](https://github.com/aenzenith/pitwall/commit/d2b254aad0736a48de8924b5db3c3cbe7f625ca6))
* **projects:** a working folder for a project whose app sits in a subfolder ([8db7371](https://github.com/aenzenith/pitwall/commit/8db737155f41033ba9e2aacb194f484c64305688))
* **projects:** Focus the terminal, every place's way to open a project ([68bb891](https://github.com/aenzenith/pitwall/commit/68bb89125c9546a5e2f7f75462248614b2df8eac))
* **projects:** what opening a project opens, picked per place in Settings › Projects ([9579ba3](https://github.com/aenzenith/pitwall/commit/9579ba3f069d10086d4b1b7e8f2712ef1fa313d9))
* **sessions:** terminals under the Sessions page's list, and a session no longer running opens again in one ([c94732e](https://github.com/aenzenith/pitwall/commit/c94732e0b73b8200106909cffcff4b4a64ef05c4))
* **switcher:** a folder of the projects folder opens as Settings › Projects says, added without a star ([588c837](https://github.com/aenzenith/pitwall/commit/588c837090a6d6ae70b5b641ea8ee9a9d3fe6082))
* **teams:** the projects in no team get their own entry, last under the sidebar's teams ([b0cff9d](https://github.com/aenzenith/pitwall/commit/b0cff9d74a193bf4cb936c0eb698ce1961d06543))
* **terminal:** one terminal panel under every page, its outputs among its tabs ([0377009](https://github.com/aenzenith/pitwall/commit/0377009fabe89bc803c090ed307cf7aae258dd13))
* **terminal:** past Claude sessions beside the terminal, picked up again in a tab ([fccdbbe](https://github.com/aenzenith/pitwall/commit/fccdbbe0abaae9fe07d4114a87dfca064fd6ef73))
* **terminal:** tabs that drag into order, and one + for a shell or Claude ([b9f2332](https://github.com/aenzenith/pitwall/commit/b9f2332c0eb36eefa7c80dee95da18e99c515386))
* **today:** the day's Claude tokens and their share of the weekly limit ([30286c7](https://github.com/aenzenith/pitwall/commit/30286c754f9721e995f071f2cd2d2d32a3180ad4))


### Bug Fixes

* **files:** the Markdown preview's styles stay in the preview ([d2dc4fc](https://github.com/aenzenith/pitwall/commit/d2dc4fc0284106ca1792c9caf6cfc46c3984789f))
* **terminal:** picking a project on the Track page keeps the panel open, and the standings no longer stretch ([3ae824e](https://github.com/aenzenith/pitwall/commit/3ae824ea0ad03a757bdb0778d36a0896f75c90fb))

## [1.13.0](https://github.com/aenzenith/pitwall/compare/v1.12.3...v1.13.0) (2026-10-21)


### Features

* **details:** the dev server shows its address, and its buttons step back ([a45dae0](https://github.com/aenzenith/pitwall/commit/a45dae04996a45976c72f9bc81da9d3fc4474540))
* **files:** a project's files, its changes and its history in a window of their own ([1e512fe](https://github.com/aenzenith/pitwall/commit/1e512fe1f03d72fd53936e46ba5d6a689abebb6f))
* **teams:** a team's projects hang on one line, not under a head row ([386c70e](https://github.com/aenzenith/pitwall/commit/386c70ebc33e54fc52cb52bb191ac52f377e0a6d))
* **track:** the Track card takes the details' address line, and the standings open as the list does ([21f90af](https://github.com/aenzenith/pitwall/commit/21f90af71e61565482dffdc44c88f93c847b6bfe))


### Bug Fixes

* **claude:** hook events piled up while Pitwall was closed no longer stall its start ([d60274b](https://github.com/aenzenith/pitwall/commit/d60274bcfef7000a9eea2ffdf8cde7d986c967d3))
* **commands:** a command marked ask first never comes back on its own ([f9f8f95](https://github.com/aenzenith/pitwall/commit/f9f8f95e1b7dfe66485034ffaaacfba6b93730e1))
* **commands:** build commands run and can be saved like any other ([433b494](https://github.com/aenzenith/pitwall/commit/433b4947cabec5da4798e6484e1256c9bde50965))
* **deps:** a migration status read never goes through Poetry or Pipenv ([ea3f146](https://github.com/aenzenith/pitwall/commit/ea3f14622ebee0a6077221479697132eae4df23f))
* **discover:** a package.json that isn't a file is passed over ([85b06b3](https://github.com/aenzenith/pitwall/commit/85b06b3a86be35fd6308ce00b52f9f15c465df69))
* **git:** Pitwall's git reads run no program a repository names, and give up in time ([bed8661](https://github.com/aenzenith/pitwall/commit/bed8661defc80da8ea867668e86320c7af0a7504))
* **links:** the link dialog changes only its own project's links ([4cfe9fc](https://github.com/aenzenith/pitwall/commit/4cfe9fc7f174230c67fb892182a3eb8b0f12c57e))
* **projects:** a .env or package.json that isn't a plain file no longer freezes Pitwall ([49340b0](https://github.com/aenzenith/pitwall/commit/49340b0f1f0a666b6abdbb729c4470caf62f3236))
* **projects:** a damaged project list is set aside, never written over ([f02a577](https://github.com/aenzenith/pitwall/commit/f02a5778a50c5289304b544236a53705d5d5947a))
* **servers:** a process group that ended is never signalled again ([d5e8b3a](https://github.com/aenzenith/pitwall/commit/d5e8b3a30bf833a4e44b08a5616ef94e9c99f19a))
* **servers:** a project's folder is listed off the core's lock ([3013c9e](https://github.com/aenzenith/pitwall/commit/3013c9ed1f6e0ed9ba27ee3e0565ba5f5fe09028))
* **terminal:** clicking the tab already shown puts the keyboard in its terminal ([bcd79bc](https://github.com/aenzenith/pitwall/commit/bcd79bc96d0c0066a986ebead4df8a2635b78681))
* **terminal:** quitting ends what a tab runs in the background ([fb26f15](https://github.com/aenzenith/pitwall/commit/fb26f15331a045873c8087d3b94dcaec714b4f2e))
* **windows:** no window leaves Pitwall's own pages ([2a8569b](https://github.com/aenzenith/pitwall/commit/2a8569b212ab1a5f846b8a1aa2994cd8e73b6fec))

## [1.12.3](https://github.com/aenzenith/pitwall/compare/v1.12.2...v1.12.3) (2026-10-19)


### Bug Fixes

* **notify:** a Claude notification's click no longer covers the session ([616612a](https://github.com/aenzenith/pitwall/commit/616612a6402925c9729866c88b5bde9e5901c221))

## [1.12.2](https://github.com/aenzenith/pitwall/compare/v1.12.1...v1.12.2) (2026-10-18)


### Bug Fixes

* **start:** Fable is one of the models a session starts with ([1215292](https://github.com/aenzenith/pitwall/commit/12152922111cd361da1b8230e5674cb2d8b83cb1))
* **terminal:** going to a Claude tab counts its finished turn as seen ([36d2d6c](https://github.com/aenzenith/pitwall/commit/36d2d6c5ccf6c4f0d9dac4bbe3ab4261db02385d))
* **terminal:** New Claude's choices open on a right-click ([98214fe](https://github.com/aenzenith/pitwall/commit/98214fe6fd57376cc7544b5f4fa8d0480c9cbe6e))

## [1.12.1](https://github.com/aenzenith/pitwall/compare/v1.12.0...v1.12.1) (2026-10-16)


### Bug Fixes

* **deps:** a status read never makes a Python environment again ([eb37384](https://github.com/aenzenith/pitwall/commit/eb37384c7c9d115b659a38f0eb06464cbcee8ced))
* **hooks:** a hook of the user's own stays, and a linked settings file stays linked ([38f04ee](https://github.com/aenzenith/pitwall/commit/38f04eee152889e24cff8ca01a5840a0a9f81e7d))
* **terminal:** a long paste no longer freezes the app ([4af58f7](https://github.com/aenzenith/pitwall/commit/4af58f73cd712bc4afe37e01e428c74865908ee6))

## [1.12.0](https://github.com/aenzenith/pitwall/compare/v1.11.0...v1.12.0) (2026-10-15)


### Features

* **commands:** commands that ask first wait for you ([3b45c75](https://github.com/aenzenith/pitwall/commit/3b45c75743e5e22d52636fc4b67ec526f4a188aa))


### Bug Fixes

* **board:** cards and backups keep what they should ([ff508ab](https://github.com/aenzenith/pitwall/commit/ff508ab381cdbc0d646f84f9bb41f423bb1c22ac))
* **claude:** a turn stopped with Esc ends at once, quietly ([fb3b04e](https://github.com/aenzenith/pitwall/commit/fb3b04ee90721ffe7e1d3000dea90e71edfa67a9))
* **claude:** a working session shows at once, and a nested project's turn is told once ([5df5367](https://github.com/aenzenith/pitwall/commit/5df5367496e03e83c9b4d4a16a85898f3a905a33))
* **cli:** the command line and links, steadier ([9f06a82](https://github.com/aenzenith/pitwall/commit/9f06a828dd54dac207756411cfc07300d934305f))
* **commands:** a production build is refused however it is started ([44788e7](https://github.com/aenzenith/pitwall/commit/44788e7632e0a96a781ef1617a578dea4b962576))
* **fuel:** Claude Haiku 5.5 is priced ([9771d92](https://github.com/aenzenith/pitwall/commit/9771d928a75cb41a26d7d40e5a847f21a9468a72))
* **phone:** a refused message never shows part of the token ([202c275](https://github.com/aenzenith/pitwall/commit/202c275dc0fb2aca9038d02fee9f4bf20124afe5))
* **servers:** a server starts on its own port, and a missing folder says so ([83ea40f](https://github.com/aenzenith/pitwall/commit/83ea40f083ff32a8fc9f26d644ec2ab8ece947e7))
* **servers:** an error line follows the app's language ([a25aa46](https://github.com/aenzenith/pitwall/commit/a25aa46c79dec5baeb0447c0b1f560f594674cc9))
* **servers:** one server per project, wherever it is started ([55ce8d2](https://github.com/aenzenith/pitwall/commit/55ce8d278b9ccae0dc00b79d8bbc35b0e06e8bfb))
* **ui:** buttons stay in reach in a narrow window and with many tabs ([206b3fd](https://github.com/aenzenith/pitwall/commit/206b3fdafedd5fd93237ed27766d0f5fcf2a0e6f))

## [1.11.0](https://github.com/aenzenith/pitwall/compare/v1.10.0...v1.11.0) (2026-10-14)


### Features

* **capture:** a board card written in the quick switcher ([909bb10](https://github.com/aenzenith/pitwall/commit/909bb109c32c76970a557a416c33b83197147839))
* **cli:** the pitwall command and pitwall:// links ([0b4c966](https://github.com/aenzenith/pitwall/commit/0b4c966e68d96359ec99a5ac82df77c0f8289c89))
* **flag:** the chequered flag, what is still open before you leave ([ec7a757](https://github.com/aenzenith/pitwall/commit/ec7a75741edc64a528932f4dad5923c8dc757490))
* **projects:** a project's own three-letter code ([f9d9417](https://github.com/aenzenith/pitwall/commit/f9d94177de095ced7aaac4885a536df3212375fb))
* **setup:** the mini tower in step five, and a sixth step for alerts ([850b1b6](https://github.com/aenzenith/pitwall/commit/850b1b6bb5c877c042d8962e4bef885821d97307))
* **start:** Claude's model and mode, and cards given at the refill ([778c34f](https://github.com/aenzenith/pitwall/commit/778c34f8897a0ed188c64b06e794c8f169add00f))
* **tower:** the mini tower, a small window over every other ([fe4b956](https://github.com/aenzenith/pitwall/commit/fe4b9563118b9be4e5db6f3350d5b0b51e5de9e3))
* **track:** Track and Fuel in the light theme ([7ead96a](https://github.com/aenzenith/pitwall/commit/7ead96ad1b0ca21936664c9f7a68d1eb19918cf2))


### Bug Fixes

* **tray:** no crash at quit while the menu bar item redraws ([bb7c077](https://github.com/aenzenith/pitwall/commit/bb7c077c872d6d8bdf4f3e2f83da549aa0085347))

## [1.10.0](https://github.com/aenzenith/pitwall/compare/v1.9.0...v1.10.0) (2026-10-13)


### Features

* **backup:** export and import in Settings, and folders that moved ([fff83bc](https://github.com/aenzenith/pitwall/commit/fff83bc1c648c566b8f9440d7aa9d00729e8da7b))
* **notifications:** quiet mode, what you missed, a switch per event ([54fe93d](https://github.com/aenzenith/pitwall/commit/54fe93d21dff6452cec1e756fda850183979dbd4))
* **output:** search, an error filter, from an error to the editor ([d5433a1](https://github.com/aenzenith/pitwall/commit/d5433a11ba573b25cf6e7bae2ee03b9a292e5942))
* **phone:** the pit board on your phone, by ntfy, Telegram or a webhook ([26c7e5e](https://github.com/aenzenith/pitwall/commit/26c7e5efcecd5ecfbb710922632b22ee1292c2f5))
* **radio:** the team radio, Pitwall as an MCP server for Claude Code ([ae1bf8b](https://github.com/aenzenith/pitwall/commit/ae1bf8b8f8fd083510bfcb7ad2e9d4cf59effd57))
* **resume:** what was open at the last quit comes back at launch ([8b2f735](https://github.com/aenzenith/pitwall/commit/8b2f7352a2e62b119446f5368dc5aa89b9636332))
* **setup:** a first run in four steps, and new projects are offered ([dd7a770](https://github.com/aenzenith/pitwall/commit/dd7a770fc775ad33767cd2a32f56d966f5e06ba0))
* **teams:** projects in teams, ordered, started and stopped together ([6c5f57f](https://github.com/aenzenith/pitwall/commit/6c5f57f3e580bc544fb64d4ef1846c5b5a191bcd))
* **theme:** a light theme, chosen in Settings as System, Dark or Light ([aab69e1](https://github.com/aenzenith/pitwall/commit/aab69e17044ae2dd7641bd7eba80452b243272a2))
* **whats-new:** this version's notes, shown once after an update ([fce79cd](https://github.com/aenzenith/pitwall/commit/fce79cdbcca5be50a5f5237267bda3e9c1625e41))


### Bug Fixes

* **dialogs:** a dialog no longer opens with a button focused ([10bf8b8](https://github.com/aenzenith/pitwall/commit/10bf8b8597543295f9f76997f5f111e7349d6a4b))
* **servers:** a server restarted right after its start keeps its port ([0b1ec9e](https://github.com/aenzenith/pitwall/commit/0b1ec9e4204a08c4c631ec829e15c69ef8aef0ad))
* **tray:** the popover no longer opens on another screen ([e63768c](https://github.com/aenzenith/pitwall/commit/e63768c3748c7134a36984962dd31b18ae9fd0df))

## [1.9.0](https://github.com/aenzenith/pitwall/compare/v1.8.1...v1.9.0) (2026-10-12)


### Features

* **fuel:** Settings sets how often Claude's limits are asked for ([f89f0cc](https://github.com/aenzenith/pitwall/commit/f89f0ccf2827fcd592a8c7ea8e7738028c92f3d8))
* **popover:** Claude's fuel takes the foot of the popover ([6677371](https://github.com/aenzenith/pitwall/commit/667737108dca6dd0e98b983ef5ac5747cc90b5a9))
* **tray:** coloured counts and Claude's fuel beside the menu bar icon ([3733ff9](https://github.com/aenzenith/pitwall/commit/3733ff96c0e0c5931b3265e2c3dfb4dd0b5b4b80))

## [1.8.1](https://github.com/aenzenith/pitwall/compare/v1.8.0...v1.8.1) (2026-10-07)


### Bug Fixes

* **track:** a double click in the tower opens the editor ([130dfb5](https://github.com/aenzenith/pitwall/commit/130dfb5276217e566cd93df5aa14ef8bc988dcb2))

## [1.8.0](https://github.com/aenzenith/pitwall/compare/v1.7.1...v1.8.0) (2026-10-06)


### Features

* **sessions:** a session that just stopped opens again in a terminal ([3e08eb9](https://github.com/aenzenith/pitwall/commit/3e08eb9bbb72f72283e51bf1a89f9bef1094e36c))
* **terminal:** a Claude tab takes its session's name ([db9b622](https://github.com/aenzenith/pitwall/commit/db9b622c83a292c8a274c0f92d500fb4042d6943))


### Bug Fixes

* **deps:** a migrate is confirmed in a dialog ([654dccc](https://github.com/aenzenith/pitwall/commit/654dccc35d098d9d3c700518c8dc84082f942849))

## [1.7.1](https://github.com/aenzenith/pitwall/compare/v1.7.0...v1.7.1) (2026-10-05)


### Bug Fixes

* **claude:** a session stays at work through a long tool call ([c521d7b](https://github.com/aenzenith/pitwall/commit/c521d7b2005dea4831f89b458694806fb7be19c6))
* **claude:** a turn is announced once ([ee2eddb](https://github.com/aenzenith/pitwall/commit/ee2eddb30dcd70a892db5a1cdaad5e2f3c5fb7c8))
* **day:** a stash isn't listed among the day's commits ([771df75](https://github.com/aenzenith/pitwall/commit/771df756d652b3aa549fb2c8826c87f2d7c5cb09))
* **deps:** PHP's "&gt;8.1" and "&lt;=8.3" read as Composer reads them ([01102e7](https://github.com/aenzenith/pitwall/commit/01102e7ae781b69d26459cd49123d72580309213))
* **sessions:** "Working for" counts from the prompt ([50f22e1](https://github.com/aenzenith/pitwall/commit/50f22e12f33972041c14a4b13cf3d4ef2e2116ce))
* **switcher:** the highlight keeps to the match after an emoji ([da83e0f](https://github.com/aenzenith/pitwall/commit/da83e0f09e1c6352c779f3947ad481846ba4720c))
* **ui:** the sidebar's version is set smaller ([6dea488](https://github.com/aenzenith/pitwall/commit/6dea488190495cd405978d20da3c03bf52a05f94))

## [1.7.0](https://github.com/aenzenith/pitwall/compare/v1.6.0...v1.7.0) (2026-10-05)


### Features

* **sessions:** a project picker in place of "Listed projects only" ([dc261c5](https://github.com/aenzenith/pitwall/commit/dc261c5663e5753ad09585325cc2e6c8952b7c67))
* **update:** Pitwall updates itself and puts back what was open ([d52e274](https://github.com/aenzenith/pitwall/commit/d52e274149ec0b3f19d069545126ad8a67b6eda6))


### Bug Fixes

* **track:** a press on the stage folds the page's terminals ([2580fc3](https://github.com/aenzenith/pitwall/commit/2580fc3370d853425a117e8960fce58fc4c52993))
* **track:** an opening terminal panel leaves the circuit as it is ([93d460c](https://github.com/aenzenith/pitwall/commit/93d460c63505fb04b11f2cd6a352d798cd48b4f5))
* **track:** the page's terminals come up at 350 px ([5eca79e](https://github.com/aenzenith/pitwall/commit/5eca79ed71a7340dd77b0f49cd7c1c7ee7dcc7e9))

## [1.6.0](https://github.com/aenzenith/pitwall/compare/v1.5.0...v1.6.0) (2026-10-05)


### Features

* **track:** the page's terminals start collapsed ([89cc967](https://github.com/aenzenith/pitwall/commit/89cc9677ba0c6136384f54414a25c260b1cdfec6))


### Bug Fixes

* **terminal:** a collapsed panel leaves the keyboard alone ([ea803b2](https://github.com/aenzenith/pitwall/commit/ea803b2d7105fb50cad58bd1a76f28e207b46af4))

## [1.5.0](https://github.com/aenzenith/pitwall/compare/v1.4.1...v1.5.0) (2026-10-05)


### Features

* **claude:** a session comes up on the Track page when started there ([3ab01ce](https://github.com/aenzenith/pitwall/commit/3ab01cec6b5c33f3d21f333008579992d3382a13))
* **terminal:** Claude's state on a terminal's tab ([761078e](https://github.com/aenzenith/pitwall/commit/761078e8e862b8c707bd240078e3a72ef30bdaaf))
* **track:** the selected project's terminals along the page's bottom ([02c38d5](https://github.com/aenzenith/pitwall/commit/02c38d522d2c0892758227f427e51e3cff5bbedb))


### Bug Fixes

* **claude:** a session stays at work while its subagents run ([c4b59de](https://github.com/aenzenith/pitwall/commit/c4b59deec039a6ce5b4a21c747e8876bade196bf))

## [1.4.1](https://github.com/aenzenith/pitwall/compare/v1.4.0...v1.4.1) (2026-10-04)


### Bug Fixes

* **claude:** a session comes up at the card given last ([64be2da](https://github.com/aenzenith/pitwall/commit/64be2daf8808f5c6fc1f2833b748fe0a660ac143))
* **registry:** other participants' servers shown within a second ([7ebd1af](https://github.com/aenzenith/pitwall/commit/7ebd1afcff268b63779090f220274d882333f4d1))
* **sessions:** all time keeps counting a session's time ([0f3e4f4](https://github.com/aenzenith/pitwall/commit/0f3e4f42259be0487d85a2214c40b97711688d3a))
* **ui:** the days picker follows the clock past midnight ([0a7f6ff](https://github.com/aenzenith/pitwall/commit/0a7f6ff4a139d8ea2dcf66902b07075dfe37174e))

## [1.4.0](https://github.com/aenzenith/pitwall/compare/v1.3.0...v1.4.0) (2026-10-04)


### Features

* **board:** a mark at each column's head ([e94ff91](https://github.com/aenzenith/pitwall/commit/e94ff9125c98a3287b44d4bbbe298c96dc02ee7f))
* **board:** a note's image opens large ([38b3abf](https://github.com/aenzenith/pitwall/commit/38b3abf89ca6715bd4620d354443a7081f8ce070))
* **board:** the done cards of earlier days ([9f4fade](https://github.com/aenzenith/pitwall/commit/9f4fade02da5d0acd906fd6271d2f7861041fb17))
* **claude:** a session comes up where it was started ([36000a1](https://github.com/aenzenith/pitwall/commit/36000a129664d9cc05b03ed0f636ecd6d14e19a1))
* **sessions:** a session's terminal sits under its details ([255c291](https://github.com/aenzenith/pitwall/commit/255c291148b927e47ea9501d84446c9b7a0fa9d9))
* **sessions:** the sessions of earlier days ([e139598](https://github.com/aenzenith/pitwall/commit/e139598ee0b09ef1aa4b58b43b01eae2215141e3))
* **track:** each Claude session a light that drives to the pit wall ([03e56e9](https://github.com/aenzenith/pitwall/commit/03e56e9fd62a49294353e71451e5e146c19fd4a9))
* **ui:** the folder picker opens in the projects folder ([2f21681](https://github.com/aenzenith/pitwall/commit/2f21681005bfc59f05b6df1666bf6b5556274f15))


### Bug Fixes

* **board:** a selected card grows to its buttons instead of jumping ([e7f97ec](https://github.com/aenzenith/pitwall/commit/e7f97ecc99a7027053310cafb4371225559abc09))
* **fuel:** an ember's glow no longer ends at its cell's edge ([3b56fd8](https://github.com/aenzenith/pitwall/commit/3b56fd834e73f8861bba2b66f2ec3a31b5fbcdf3))
* **tray:** the popover fades in ([2b2000c](https://github.com/aenzenith/pitwall/commit/2b2000cc92f8821de27ee242f05a3156cbd409dc))
* **window:** the Claude filter is named "Needs attention" ([5611652](https://github.com/aenzenith/pitwall/commit/5611652f67ebbb7fb96d50a573d490b2bfeaac84))

## [1.3.0](https://github.com/aenzenith/pitwall/compare/v1.2.0...v1.3.0) (2026-10-04)


### Features

* **track:** a Track page, every project on a circuit ([a3170f8](https://github.com/aenzenith/pitwall/commit/a3170f8a3a6327022422449e26103190f7dcb2b9))


### Bug Fixes

* **board:** a card takes its session however late Claude lists it ([e0672c5](https://github.com/aenzenith/pitwall/commit/e0672c5c2b81cb6663f890756be2ff2458a88f06))
* **core:** the app leaves the Claude session it was started from ([8e9db7c](https://github.com/aenzenith/pitwall/commit/8e9db7c0cb26d82474fc375ddba95e207eb3d411))

## [1.2.0](https://github.com/aenzenith/pitwall/compare/v1.1.1...v1.2.0) (2026-10-03)


### Features

* **board:** a card in review follows its session back to Claude ([2805437](https://github.com/aenzenith/pitwall/commit/2805437e79d807c05c67cf808af7642fd4a8e2b9))
* **board:** images pasted into a card's note ([12d3f77](https://github.com/aenzenith/pitwall/commit/12d3f776d6f146a1593a78f2a6fd2ef03b78c621))
* **board:** the picker shows where Claude waits on you ([0b252a8](https://github.com/aenzenith/pitwall/commit/0b252a8e1bd4e157f1219caa2b85d79761ab6a3d))

## [1.1.1](https://github.com/aenzenith/pitwall/compare/v1.1.0...v1.1.1) (2026-10-03)


### Bug Fixes

* **shell:** commands run with the terminal's environment ([fe6c912](https://github.com/aenzenith/pitwall/commit/fe6c9124d07df94dabcf7c12c03cbf626d1d5236))

## [1.1.0](https://github.com/aenzenith/pitwall/compare/v1.0.0...v1.1.0) (2026-10-03)


### Features

* **a11y:** keyboard and VoiceOver through lists, tabs and timelines ([b63ce3a](https://github.com/aenzenith/pitwall/commit/b63ce3aca810150878dc97b515c9b7292e4c4276))
* **board:** a Board page, cards of work given to Claude ([012c713](https://github.com/aenzenith/pitwall/commit/012c7137f6267cdc000d1e8f9a546d976cbb0ef4))
* **browser:** "Open in browser" brings the project's tab forward ([b1e4cc7](https://github.com/aenzenith/pitwall/commit/b1e4cc77cb635d25aa3302525f14e988c4f369fe))
* **claude:** a session in the day view brought up where it runs ([90573f2](https://github.com/aenzenith/pitwall/commit/90573f225fdf215bef0f8accffbd6b4d6c6ff27b))
* **claude:** Claude's state at once, from its hooks and file events ([5f6b825](https://github.com/aenzenith/pitwall/commit/5f6b8255bc4a927d7d5d752fd4ab125e055546af))
* **day:** a timeline of the day, with Claude's sessions by name ([7d856ef](https://github.com/aenzenith/pitwall/commit/7d856ef230e3b589976f84c348c6e7f640b3f473))
* **day:** Claude's dot placed as in the other lists ([a9f022a](https://github.com/aenzenith/pitwall/commit/a9f022a457c211ff2fd9eb3280b016765f0e3e3e))
* **day:** the day's sessions listed without Claude's mark ([4012411](https://github.com/aenzenith/pitwall/commit/4012411a23b15ce47d58d010fe2927fc7200e9e2))
* **detail:** Claude's card right under the dev server ([ce5305e](https://github.com/aenzenith/pitwall/commit/ce5305e0464d0cb88756c1325d07ac382833a825))
* **detail:** Claude's card without a box, its state in the spark ([3906c22](https://github.com/aenzenith/pitwall/commit/3906c2229cfac5312d0a8ac1d8a165ad1e0b4be2))
* **detail:** no "open in its window" note under a stopped server ([f4f2713](https://github.com/aenzenith/pitwall/commit/f4f2713de7e36d9f76952896f8153f03529a9166))
* **fuel:** the cluster over a living ground, Claude's plan by its logo ([095ba9e](https://github.com/aenzenith/pitwall/commit/095ba9e11f99aaef304490ae7ada33c5a3d065bc))
* **fuel:** the Fuel page on the window's own ground ([01f552e](https://github.com/aenzenith/pitwall/commit/01f552ed86b28bf9ae952161df14abf28e1a41d6))
* **fuel:** the Fuel page, Claude's plan limits and today's tokens ([b74bbb6](https://github.com/aenzenith/pitwall/commit/b74bbb6990c223c8fe9dc16106ab510622905f3f))
* **garage:** a Garage page, each project's dependencies checked ([67124ca](https://github.com/aenzenith/pitwall/commit/67124ca4afd54f88296f5d874198faa9d9878b0d))
* **hooks:** Pitwall itself as Claude's hook on Windows and Linux ([b62d084](https://github.com/aenzenith/pitwall/commit/b62d0849b5aa9213435b924081ef4dbb36e57fcd))
* **links:** a project's other addresses, one click away ([859f94f](https://github.com/aenzenith/pitwall/commit/859f94fb1d45963ba6cdd99f72869c6b3d592faf))
* **platform:** notifications, sounds and the tray on Windows and Linux ([8146cb8](https://github.com/aenzenith/pitwall/commit/8146cb86233536895a15db844de4f64b294c5b91))
* **platform:** servers, shells and processes on Windows and Linux ([3ee61b3](https://github.com/aenzenith/pitwall/commit/3ee61b3aff7ff515bab3a9da5335c41b306214b6))
* **search:** case and accents don't count in a search ([8677c85](https://github.com/aenzenith/pitwall/commit/8677c858a03db11c265f686ec484a8c58f23e696))
* **sessions:** a Sessions page, every Claude Code session in one place ([610234e](https://github.com/aenzenith/pitwall/commit/610234eb34a5c21bf5c2490338a1e69d39fed84c))
* **sessions:** the session's terminal, or Claude's last message ([1a3a821](https://github.com/aenzenith/pitwall/commit/1a3a821c1decdfc844c741737f9ce455d547b123))
* **settings:** an icon on each settings tab ([4f0fbc9](https://github.com/aenzenith/pitwall/commit/4f0fbc9a3e19ce8b4d6eb337fb6def805dd39c02))
* **settings:** Pitwall for VS Code, and whether the editor has it ([c9654c4](https://github.com/aenzenith/pitwall/commit/c9654c48a5c49d6de0d54c4c6c98a989aafbacd5))
* **sounds:** Pitwall's own sounds, one per event ([fbc2a43](https://github.com/aenzenith/pitwall/commit/fbc2a43157369f85b59bc7253506e3bca1e0928f))
* **switcher:** `/` lists the window's pages ([9ae8475](https://github.com/aenzenith/pitwall/commit/9ae847584d8a06dfda926947db968e7b33d532c2))
* **switcher:** links searched and opened from the quick switcher ([03cff5f](https://github.com/aenzenith/pitwall/commit/03cff5ff57ff37004363875e92f4f4dcfc1ffee1))
* **switcher:** project commands run from the quick switcher ([efec8b5](https://github.com/aenzenith/pitwall/commit/efec8b512badfc7703f7c0e9362709e29c3db104))
* **ui:** Claude's filled logo everywhere, notifications included ([33e9337](https://github.com/aenzenith/pitwall/commit/33e93376ecca7966348f5d1fd344742019c0e223))
* **ui:** Ctrl for ⌘ and the system's title bar on Windows and Linux ([84ff4e3](https://github.com/aenzenith/pitwall/commit/84ff4e3cf518026b6b3dae84b46a4a36bb8196fd))
* **ui:** the hand cursor over whatever can be clicked ([bb913aa](https://github.com/aenzenith/pitwall/commit/bb913aaf9adb1e272df498718c17a4b788b0c342))
* **window:** dialogs closed by a click outside; sidebar entries with icons ([16b7e13](https://github.com/aenzenith/pitwall/commit/16b7e13224cc4a8654cc993f2ed7844747f9b972))


### Bug Fixes

* **core:** a live window's servers never reaped; starts and stops made safe ([434dfcc](https://github.com/aenzenith/pitwall/commit/434dfcc09ae6f4d47186f015b638b6a4f1da6eee))
* **i18n:** the Claude section's label read from the catalog ([0a888a5](https://github.com/aenzenith/pitwall/commit/0a888a58e1b1ef9e118a304e207fccf89daaa169))
* **notify:** macOS notifications shown again ([ebe34df](https://github.com/aenzenith/pitwall/commit/ebe34df23c9ea589e0dd93d7d438456480e2991b))
* **switcher:** opened apps no longer wait behind the switcher ([bef7fa6](https://github.com/aenzenith/pitwall/commit/bef7fa67f9c7910f86692bdf43ee458d78aa964f))
* **switcher:** the search never replaced by Pitwall's window ([22d12d6](https://github.com/aenzenith/pitwall/commit/22d12d6de32a68a82265be50839437e5c8476f3a))
* **tray:** the popover no longer brings Pitwall's window up ([3ca40dc](https://github.com/aenzenith/pitwall/commit/3ca40dcf664cb75ae37c4c0ad2695a424b92d3c6))
* **ui:** settings kept while typed, Enter on the switcher's own row ([d19e013](https://github.com/aenzenith/pitwall/commit/d19e013f05e499d1c10f935a8a76fbe754fc4294))
* **ui:** the sidebar marks the page shown with aria-current ([14b374c](https://github.com/aenzenith/pitwall/commit/14b374c9d618c4d52abdb7c29547b5f349d18cd9))


### Performance

* **window:** the main window and the switcher made on first use ([487fce9](https://github.com/aenzenith/pitwall/commit/487fce93282ac2afa6c8e39df9c4d11651c25f67))
