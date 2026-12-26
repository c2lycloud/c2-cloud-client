// The customer's own key: the settings tab "security", the bar over a
// conversation while the files are locked, and unlocking by itself after the server was
// started again. The key itself stays in the program (own_key in main.rs); here there is
// only the recovery code, for as long as it is shown. What the server says is the state
// ("vault"), whole each time. Loaded after app.js and uses its helpers.
let vault = null, vaultHave = [], vaultNote = "", vaultNoteErr = false;
// What was asked for from here and is not answered yet; `code`: with one that was typed.
let vaultAsked = null;
// The steps of a first encryption ("on") or of a new code ("change"), as far as they are.
let vaultDraft = null;
let vaultTyped = "", vaultAuto = "", vaultCopied = "", vaultFails = {};

const OWNKEY = {
  zh: {
    title: "用我自己的密钥加密",
    always: "主密钥和恢复码只在您手里。都丢了，谁都找不回数据，包括我们。服务器重启后，需要您打开客户端解锁。",
    on: "用我自己的密钥加密…", isOff: "现在没有开启。", loading: "正在读取…",
    s1: "开启前请看清楚", s1a: "密钥丢了，谁都找不回来。", s1b: "主密钥只在您这里，我们没有备份，客服也帮不了。密钥和恢复码都丢了，您的文件和对话将永久丢失，重置密码、换邮箱都没有用。",
    s2a: "服务器重启后需要您解锁。", s2b: "您在有密钥的电脑上打开客户端就会自动解锁。在那之前，对话、定时任务、「自动接着做」和手机都用不了。",
    s3a: "它保护的是硬盘和备份。", s3b: "解锁期间，服务器拿着由它导出的工作密钥，数据在内存里是明文；发给 Claude、ChatGPT 的内容和以前一样。",
    s4a: "以前留下的痕迹不能保证消失。", s4b: "开启前的内容、文件名、链接指向和删过的文件，可能还留在磁盘、日志、旧备份或旧快照里，我们不能保证彻底擦除，也不能保证哪天消失。读写大文件会变慢。",
    s5a: "开启后这些暂时用不了：", s5b: "把对话在电脑和云端之间搬动、整个账号的导出和导入、分享链接（已有的会失效）。已经存到电脑上的旧对话只能看，不能接着聊，想接着聊的请先送回云端再开启。还有派出去的任务没做完时，不能开启。",
    next: "看清楚了，下一步", cancel: "先不开启", back: "取消",
    c1: "保存恢复码", c1d: "这就是您的密钥。把它抄下来，或存到这台电脑以外的地方。离开这一步后不再显示。", copy: "复制", copied: "已复制", save: "存成文件…", saved: "我保存好了",
    c2: "把恢复码填回来", c2d: "从您自己保存的那一份，把恢复码完整填回来，可以粘贴。这样能确认您保存的那份是对的。", check: "核对", again: "没保存好，重新来",
    c3: "最后确认", k1: "我已经把恢复码保存在这台电脑以外的地方。", k2: "我明白：密钥和恢复码都丢了，谁都找不回我的数据，包括 C2 Cloud。", go: "开启加密", goChange: "换成新的恢复码",
    moving: "正在加密。对话和手机先停一下，完成后自动恢复；文件多时要几分钟，可以关掉这个窗口。", leaving: "正在关闭加密，请稍等。", closing: "正在上锁：先停下手上的事，再做一份备份。", deleting: "正在删除加密的数据。",
    open: "已开启，现在是解锁的。", backup: "最近一份加密备份", noBackup: "还没有", clearing: "正在清掉加密前的旧文件。",
    lock: "立即上锁", lockD: "停下正在做的事，关上加密盘。上锁后要您自己点解锁，客户端不会自动解锁。", lockAsk: "现在上锁？正在做的任务会停下来，手机也用不了，直到您解锁。",
    change: "换恢复码…", changeD: "旧码作废。其他电脑要重新输入新码。", test: "核对恢复码…", testD: "确认您保存的那份还对不对，不会改动任何东西。", testOk: "对的，就是现在这个恢复码。",
    devices: "哪些设备可以用", devicesD: "别的电脑要输入一次恢复码；手机和终端由您在这里逐台允许。", computer: "电脑", phone: "手机", terminal: "终端", here: "这台", allow: "允许", deny: "不再允许", needsCode: "要在那台电脑上输入恢复码", in: "可以用",
    off: "关闭加密…", offD: "把文件搬回普通的文件夹。要输入一次恢复码。", offAsk: "关闭后，服务器硬盘上的文件不再用您的密钥加密。输入恢复码确认：",
    locked: "已上锁", lockedD: "您的文件和对话都锁着，在解锁之前谁都打不开，包括我们。", unlock: "解锁", unlockCode: "用恢复码解锁", codePh: "恢复码",
    needCode: "这台电脑还没有密钥。输入恢复码后就能用，密钥会存在这台电脑的系统钥匙串里。", noKey: "这台电脑没有密钥。请在开启加密的那台电脑上打开客户端，或输入恢复码。", prove: "确定",
    opening: "正在解锁，请稍等。", older: "能确认完好的最近一份备份是 {t} 的，不能确定它就是最新的。那之后如果还有改动，会丢失。用这一份恢复？", olderGo: "用这一份恢复",
    lost: "服务器上的加密盘已经丢失。解锁时会用最近一份加密备份重新建一个，要几分钟。",
    stuck: "还没锁上", stuckD: "已经关上门，但还没有完全锁好：{why}", retry: "再试一次", without: "不备份，直接上锁", withoutAsk: "最近一份备份之后的改动只在这台服务器上。仍然直接上锁？",
    auto: "服务器重启过，已用您的密钥解锁。", done: "好了。", doneOn: "已开启加密。", doneOff: "已关闭加密。", doneChange: "已换成新的恢复码，旧的不能用了。",
    typo: "恢复码输错了：有字符抄错或漏了。", another: "这不是刚才显示的那个恢复码。", anotherNow: "这不是现在用的恢复码。", wrong: "这个恢复码打不开您的文件。请看看是不是旧的那个。", busy: "正在处理…", offline: "要先连上服务器。",
    barLocked: "您的文件已上锁。", barCode: "这台电脑要先输入恢复码才能用。", barMoving: "正在加密，请稍等。", barStuck: "上锁没有完成。", barGo: "去处理",
    leaves: "这台电脑上的密钥会一起删除。没有恢复码，谁都找不回您的数据，所以请先从您保存的那份填入恢复码。找不到了，就先别删：到「安全」里换一个新的恢复码。", leavesGo: "核对并删除",
    held: "没有发送，文字还在输入框里。能用之后再发。", lockedView: "能用之后才看得到这段对话。", notNow: "现在做不了这一步。", localOnly: "这个对话保存在这台电脑上。文件加密期间只能看，不能接着聊；要接着聊，请新开一个对话。",
    barLost: "这台电脑上的密钥不见了，请补填恢复码。", barBlind: "读不出这台电脑钥匙串里的密钥。",
    lostD: "这台电脑的钥匙串里没有您的密钥了。现在还能用，但服务器一重启，加密备份就会停，这台电脑也不能自动解锁。填一次恢复码，密钥会重新存进钥匙串。",
    lostNow: "服务器已经重启过：加密备份现在是停着的，过一小时还不能开始新的事。",
    blindD: "这台电脑的钥匙串没有让我们读出密钥，可能是没有允许访问。服务器重启后，加密备份会停，也不能自动解锁。允许访问后重新打开客户端，或者在这里填恢复码。",
    notHere: "这台服务器还不提供。", leavesWait: "现在还不能确定哪把密钥有效，先不能删除。请连上这个账号，等它核对完再试。", clip: "剪贴板里可能还留着恢复码，没能清掉。请复制一段别的内容把它盖掉。",
    unsure: "连接断过，刚才那一步的结果不确定，下面是现在的情况。", soonChange: "已换成新的恢复码。旧码还在清除，还没有确认失效，之后可以在这里再看。",
    file: "C2 Cloud 恢复码", fileText: "这是 C2 Cloud 的恢复码。丢了它和电脑上的密钥，谁都找不回数据，包括 C2 Cloud。\n不要放在开启加密的那台电脑上。",
  },
  fr: {
    title: "Chiffrer avec ma propre clé",
    always: "La clé principale et le code de récupération ne sont que chez vous. Si vous perdez les deux, personne ne peut retrouver vos données, nous non plus. Après un redémarrage du serveur, ouvrez l'application pour déverrouiller.",
    on: "Chiffrer avec ma propre clé…", isOff: "Ce n'est pas activé.", loading: "Chargement…",
    s1: "À lire avant d'activer", s1a: "Clé perdue : personne ne peut la retrouver.", s1b: "La clé principale n'est que chez vous. Nous n'en avons aucune copie et l'assistance ne peut rien faire. Si vous perdez la clé et le code de récupération, vos fichiers et conversations sont perdus pour toujours ; changer de mot de passe ou d'adresse n'y change rien.",
    s2a: "Après un redémarrage du serveur, il faut déverrouiller.", s2b: "Ouvrir l'application sur un ordinateur qui a la clé suffit. D'ici là, les conversations, les tâches planifiées, la reprise automatique et le téléphone ne fonctionnent pas.",
    s3a: "Ce qui est protégé : le disque et les sauvegardes.", s3b: "Une fois déverrouillé, le serveur détient des clés de travail tirées de la vôtre et vos données sont en clair dans sa mémoire ; ce qui est envoyé à Claude ou ChatGPT ne change pas.",
    s4a: "Les traces d'avant peuvent rester.", s4b: "Le contenu, les noms de fichiers, les cibles des liens et les fichiers effacés d'avant l'activation peuvent rester sur le disque, dans les journaux, d'anciennes sauvegardes ou d'anciens instantanés. Nous ne pouvons garantir ni leur effacement complet ni une date. Les gros fichiers seront plus lents.",
    s5a: "Indisponible pour l'instant une fois activé :", s5b: "déplacer une conversation entre l'ordinateur et le cloud, exporter ou importer tout le compte, les liens de partage (les liens existants cessent de fonctionner). Les conversations déjà conservées sur un ordinateur restent lisibles mais ne peuvent plus être poursuivies : renvoyez d'abord sur le serveur celles que vous voulez continuer. Impossible d'activer tant qu'une tâche confiée n'est pas terminée.",
    next: "J'ai lu, continuer", cancel: "Pas maintenant", back: "Annuler",
    c1: "Conserver le code de récupération", c1d: "Ce code est votre clé. Notez-le ou gardez-le ailleurs que sur cet ordinateur. Il ne sera plus affiché après cette étape.", copy: "Copier", copied: "Copié", save: "Enregistrer dans un fichier…", saved: "Je l'ai conservé",
    c2: "Saisissez le code de récupération", c2d: "À partir de votre propre copie, saisissez le code en entier (vous pouvez le coller). Cela vérifie que votre copie est juste.", check: "Vérifier", again: "Recommencer avec un autre code",
    c3: "Dernière confirmation", k1: "J'ai conservé le code de récupération ailleurs que sur cet ordinateur.", k2: "Je comprends : si je perds la clé et le code, personne ne peut retrouver mes données, C2 Cloud non plus.", go: "Activer le chiffrement", goChange: "Adopter le nouveau code",
    moving: "Chiffrement en cours. Les conversations et le téléphone s'arrêtent un moment et reprennent ensuite ; quelques minutes s'il y a beaucoup de fichiers. Vous pouvez fermer cette fenêtre.", leaving: "Désactivation du chiffrement en cours.", closing: "Verrouillage : les travaux s'arrêtent, puis une sauvegarde est faite.", deleting: "Suppression des données chiffrées en cours.",
    open: "Activé, et déverrouillé en ce moment.", backup: "Dernière sauvegarde chiffrée", noBackup: "aucune", clearing: "Les fichiers d'avant le chiffrement sont en cours d'effacement.",
    lock: "Verrouiller maintenant", lockD: "Arrête les travaux et ferme le disque chiffré. Il faudra ensuite déverrouiller vous-même, l'application ne le fera pas seule.", lockAsk: "Verrouiller maintenant ? Les tâches en cours s'arrêtent et le téléphone ne fonctionne plus jusqu'au déverrouillage.",
    change: "Changer de code de récupération…", changeD: "L'ancien code ne vaut plus rien. Les autres ordinateurs devront saisir le nouveau.", test: "Vérifier mon code…", testD: "Pour savoir si votre copie est toujours la bonne. Rien n'est modifié.", testOk: "C'est bien le code actuel.",
    devices: "Appareils autorisés", devicesD: "Un autre ordinateur doit saisir une fois le code de récupération ; les téléphones et terminaux sont autorisés ici, un par un.", computer: "Ordinateur", phone: "Téléphone", terminal: "Terminal", here: "celui-ci", allow: "Autoriser", deny: "Ne plus autoriser", needsCode: "saisir le code sur cet ordinateur-là", in: "autorisé",
    off: "Désactiver le chiffrement…", offD: "Remet les fichiers dans un dossier ordinaire. Le code de récupération est demandé.", offAsk: "Ensuite, les fichiers sur le disque du serveur ne seront plus chiffrés avec votre clé. Saisissez le code de récupération pour confirmer :",
    locked: "Verrouillé", lockedD: "Vos fichiers et conversations sont verrouillés. Personne ne peut les ouvrir avant le déverrouillage, nous non plus.", unlock: "Déverrouiller", unlockCode: "Déverrouiller avec le code", codePh: "Code de récupération",
    needCode: "Cet ordinateur n'a pas encore la clé. Saisissez le code de récupération ; la clé sera gardée dans le trousseau de cet ordinateur.", noKey: "Cet ordinateur n'a pas la clé. Ouvrez l'application sur l'ordinateur où le chiffrement a été activé, ou saisissez le code de récupération.", prove: "Valider",
    opening: "Déverrouillage en cours.", older: "La dernière sauvegarde intacte date du {t}, et il n'est pas certain que ce soit la plus récente. Ce qui a pu changer depuis sera perdu. Restaurer celle-ci ?", olderGo: "Restaurer celle-ci",
    lost: "Le disque chiffré du serveur est perdu. Le déverrouillage en recrée un à partir de la dernière sauvegarde chiffrée ; cela prend quelques minutes.",
    stuck: "Pas encore verrouillé", stuckD: "L'accès est fermé, mais le verrouillage n'est pas terminé : {why}", retry: "Réessayer", without: "Verrouiller sans sauvegarde", withoutAsk: "Ce qui a changé depuis la dernière sauvegarde n'existe que sur ce serveur. Verrouiller quand même ?",
    auto: "Le serveur a redémarré ; déverrouillé avec votre clé.", done: "C'est fait.", doneOn: "Chiffrement activé.", doneOff: "Chiffrement désactivé.", doneChange: "Le nouveau code est en place, l'ancien ne fonctionne plus.",
    typo: "Code mal saisi : un caractère est faux ou manque.", another: "Ce n'est pas le code affiché à l'instant.", anotherNow: "Ce n'est pas le code actuel.", wrong: "Ce code n'ouvre pas vos fichiers. Est-ce un ancien code ?", busy: "En cours…", offline: "Il faut d'abord être connecté au serveur.",
    barLocked: "Vos fichiers sont verrouillés.", barCode: "Saisissez d'abord le code de récupération sur cet ordinateur.", barMoving: "Chiffrement en cours.", barStuck: "Le verrouillage n'est pas terminé.", barGo: "Ouvrir",
    leaves: "La clé gardée sur cet ordinateur sera supprimée aussi. Sans le code de récupération, personne ne peut retrouver vos données : saisissez-le d'abord à partir de votre copie. S'il est introuvable, ne supprimez pas encore ; changez de code dans « Sécurité ».", leavesGo: "Vérifier et supprimer",
    held: "Rien n'a été envoyé ; votre texte est toujours dans la zone de saisie. Envoyez-le une fois l'accès rétabli.", lockedView: "Cette conversation s'affichera une fois l'accès rétabli.", notNow: "Cette action n'est pas possible pour le moment.", localOnly: "Cette conversation est conservée sur cet ordinateur. Tant que vos fichiers sont chiffrés, elle est en lecture seule ; ouvrez-en une nouvelle pour continuer.",
    barLost: "La clé n'est plus sur cet ordinateur ; saisissez le code de récupération.", barBlind: "La clé n'a pas pu être lue dans le trousseau de cet ordinateur.",
    lostD: "Votre clé n'est plus dans le trousseau de cet ordinateur. Tout fonctionne encore, mais dès que le serveur redémarre, les sauvegardes chiffrées s'arrêtent et cet ordinateur ne peut plus déverrouiller seul. Saisissez une fois le code de récupération : la clé est de nouveau conservée dans le trousseau.",
    lostNow: "Le serveur a déjà redémarré : les sauvegardes chiffrées sont arrêtées et, au bout d'une heure, rien de nouveau ne peut démarrer.",
    blindD: "Le trousseau de cet ordinateur n'a pas laissé lire la clé ; l'accès n'a peut-être pas été autorisé. Après un redémarrage du serveur, les sauvegardes chiffrées s'arrêtent et rien ne se déverrouille seul. Autorisez l'accès puis rouvrez l'application, ou saisissez ici le code de récupération.",
    notHere: "Ce serveur ne le propose pas encore.", leavesWait: "On ne sait pas encore quelle clé est la bonne ; suppression impossible pour l'instant. Connectez ce compte et attendez la vérification.", clip: "Le code de récupération est peut-être encore dans le presse-papiers et n'a pas pu être effacé. Copiez autre chose pour le remplacer.",
    unsure: "La connexion a été coupée et le résultat de la dernière étape n'est pas certain ; voici la situation actuelle.", soonChange: "Le nouveau code est en place. L'ancien est en cours de retrait ; il n'est pas encore confirmé qu'il ne fonctionne plus.",
    file: "Code de récupération C2 Cloud", fileText: "Voici le code de récupération C2 Cloud. Si vous le perdez avec la clé de l'ordinateur, personne ne peut retrouver vos données, C2 Cloud non plus.\nNe le gardez pas sur l'ordinateur où le chiffrement est activé.",
  },
  en: {
    title: "Encrypt with my own key",
    always: "The master key and the recovery code are only in your hands. Lose both and nobody can get your data back, including us. After the server restarts, open the app to unlock.",
    on: "Encrypt with my own key…", isOff: "This is off.", loading: "Loading…",
    s1: "Read this before you turn it on", s1a: "A lost key cannot be recovered by anyone.", s1b: "The master key is only with you. We have no copy and support cannot help. If you lose both the key and the recovery code, your files and conversations are gone for good; resetting a password or changing your email makes no difference.",
    s2a: "After the server restarts, you have to unlock.", s2b: "Opening the app on a computer that has the key does it. Until then conversations, scheduled tasks, going on by itself and the phone do not work.",
    s3a: "It protects the disk and the backups.", s3b: "While unlocked, the server holds working keys derived from yours and your data is in the clear in its memory; what is sent to Claude or ChatGPT is as before.",
    s4a: "Traces from before may remain.", s4b: "Contents, file names, link targets and deleted files from before may still be on the disk, in logs, old backups or old snapshots. We cannot promise that they are erased completely, or by when. Large files get slower.",
    s5a: "Not available for now once it is on:", s5b: "moving conversations between the computer and the cloud, exporting or importing the whole account, share links (existing ones stop working). Conversations already kept on a computer can still be read but not continued; send those you want to go on with back to the server first. It cannot be turned on while a task handed to another assistant is not done.",
    next: "I have read it, continue", cancel: "Not now", back: "Cancel",
    c1: "Keep the recovery code", c1d: "This code is your key. Write it down, or keep it somewhere other than this computer. It is not shown again after this step.", copy: "Copy", copied: "Copied", save: "Save to a file…", saved: "I have kept it",
    c2: "Enter the recovery code", c2d: "From your own copy, enter the whole code (you can paste it). This makes sure that your copy is right.", check: "Check", again: "Start over with another code",
    c3: "Last confirmation", k1: "I have kept the recovery code somewhere other than this computer.", k2: "I understand: if I lose both the key and the recovery code, nobody can get my data back, including C2 Cloud.", go: "Turn on encryption", goChange: "Change to the new code",
    moving: "Encrypting. Conversations and the phone pause and come back when it is done; a few minutes when there are many files. You can close this window.", leaving: "Turning encryption off.", closing: "Locking: work under way ends, then a backup is made.", deleting: "Deleting the encrypted data.",
    open: "On, and unlocked now.", backup: "Latest encrypted backup", noBackup: "none yet", clearing: "The files from before the encryption are being cleared away.",
    lock: "Lock now", lockD: "Stops what is under way and closes the encrypted disk. You then have to unlock it yourself; the app will not do it on its own.", lockAsk: "Lock now? Tasks under way stop, and the phone does not work until you unlock.",
    change: "Change the recovery code…", changeD: "The old code stops working. Other computers have to enter the new one.", test: "Check my recovery code…", testD: "To see whether your copy is still the right one. Nothing is changed.", testOk: "Yes, this is the current recovery code.",
    devices: "Devices that may use it", devicesD: "Another computer has to enter the recovery code once; phones and terminals are let in here, one by one.", computer: "Computer", phone: "Phone", terminal: "Terminal", here: "this one", allow: "Allow", deny: "Stop allowing", needsCode: "enter the recovery code on that computer", in: "allowed",
    off: "Turn encryption off…", offD: "Moves the files back into an ordinary folder. The recovery code is asked for.", offAsk: "After this, the files on the server's disk are no longer encrypted with your key. Enter the recovery code to confirm:",
    locked: "Locked", lockedD: "Your files and conversations are locked. Nobody can open them before you unlock, including us.", unlock: "Unlock", unlockCode: "Unlock with the recovery code", codePh: "Recovery code",
    needCode: "This computer does not have the key yet. Enter the recovery code; the key is then kept in this computer's keychain.", noKey: "This computer does not have the key. Open the app on the computer where encryption was turned on, or enter the recovery code.", prove: "OK",
    opening: "Unlocking, one moment.", older: "The latest backup known to be whole is from {t}, and it is not certain that it is the newest. Anything changed after it will be lost. Restore that one?", olderGo: "Restore that one",
    lost: "The encrypted disk on the server is lost. Unlocking makes a new one from the latest encrypted backup; it takes a few minutes.",
    stuck: "Not locked yet", stuckD: "The door is shut, but the lock is not complete: {why}", retry: "Try again", without: "Lock without a backup", withoutAsk: "What changed since the latest backup is only on this server. Lock anyway?",
    auto: "The server was restarted; unlocked with your key.", done: "Done.", doneOn: "Encryption is on.", doneOff: "Encryption is off.", doneChange: "The new recovery code counts now; the old one no longer works.",
    typo: "The recovery code is mistyped: a character is wrong or missing.", another: "This is not the code that was just shown.", anotherNow: "This is not the current recovery code.", wrong: "This recovery code does not open your files. Is it an old one?", busy: "Working…", offline: "Connect to the server first.",
    barLocked: "Your files are locked.", barCode: "Enter the recovery code on this computer first.", barMoving: "Encrypting, one moment.", barStuck: "The lock is not complete.", barGo: "Open",
    leaves: "The key on this computer is deleted too. Without the recovery code nobody can get your data back, so enter it first, from your own copy. If you cannot find it, do not delete yet: change the recovery code under Security.", leavesGo: "Check and delete",
    held: "Nothing was sent; your words are still in the box. Send them once your files can be used again.", lockedView: "This conversation can be read once your files can be used again.", notNow: "This cannot be done right now.", localOnly: "This conversation is kept on this computer. While your files are encrypted it can be read but not continued; start a new one to go on.",
    barLost: "The key is no longer on this computer; enter the recovery code.", barBlind: "The key could not be read from this computer's keychain.",
    lostD: "Your key is no longer in this computer's keychain. Everything still works, but once the server restarts, encrypted backups stop and this computer cannot unlock by itself. Enter the recovery code once; the key is then kept in the keychain again.",
    lostNow: "The server has already restarted: encrypted backups are stopped now, and after an hour nothing new can be started.",
    blindD: "This computer's keychain did not let the key be read; access may not have been allowed. After a restart of the server, encrypted backups stop and nothing unlocks by itself. Allow access and open the app again, or enter the recovery code here.",
    notHere: "This server does not offer it yet.", leavesWait: "It is not certain yet which key counts, so nothing can be deleted now. Connect this account, wait until that is checked, and try again.", clip: "The recovery code may still be in the clipboard; it could not be cleared. Copy something else over it.",
    unsure: "The connection was cut and it is not certain how the last step ended; this is how things stand now.", soonChange: "The new recovery code counts now. The old one is being removed; it is not confirmed yet that it no longer works.",
    file: "C2 Cloud recovery code", fileText: "This is a C2 Cloud recovery code. Lose it together with the key on the computer and nobody can get the data back, including C2 Cloud.\nDo not keep it on the computer where encryption is turned on.",
  },
};
const vt = (k, v = {}) => String((OWNKEY[prefs.lang] || OWNKEY.en)[k] || k).replace(/\{(\w+)\}/g, (_, n) => v[n] ?? "");

// The program's and the server's reasons, in words for the customer.
function vaultWhy(e) {
  const s = String(e);
  if (s.includes("ownkey: typo")) return vt("typo");
  if (s.includes("ownkey: another")) return vt(vaultDraft ? "another" : "anotherNow");
  if (s.includes("ownkey: none")) return vt("noKey");
  if (/not the recovery code your files are encrypted with/.test(s)) return vt("wrong");
  return serverText(s);
}
const ownKey = (what, more = {}) => invoke("own_key", { what, member: vault.member, ...more });
const vaultKeyFor = ownKey;
const vaultId = () => `v${Date.now().toString(36)}${Math.random().toString(36).slice(2, 10)}`;
const vaultHas = () => vaultKeys() > 0;
const vaultShut = () => !!vault && vault.phase !== "off" && (vault.phase !== "open" || !vault.known);

// Encrypted, or on the way there or back: conversations do not move between here and the server.
const vaultOn = () => !!vault && vault.phase !== "off";
// What keeps them from being used here, in one sentence.
const vaultWhere = () => ({ open: "barCode", moving: "barMoving", stuck: "barStuck", opening: "opening", closing: "closing", leaving: "leaving", left: "leaving", deleting: "deleting" })[vault.phase] || "barLocked";
// While the files are locked, or this computer has not shown the key: says so in the open
// conversation, once, and true.
function vaultHolds(what = "held") {
  if (!vaultShut()) return false;
  document.querySelectorAll(".vaultheld").forEach((n) => n.remove());
  add(el("div", "note err vaultheld", escHtml(vt(vaultWhere()) + " " + vt(what))));
  return true;
}
// Open to this computer again: what was under way goes on, and the conversation is read. Read
// only, as after a reconnection: a message being redone, the folder picked for the next one and
// the words in the box are the customer's, and stay.
function vaultFree() {
  document.querySelectorAll(".vaultheld").forEach((n) => n.remove());
  resendUnacked();
  if (current && !(typeof isLocal === "function" && isLocal(current))) loadHistory(current);
}

// Sent just before it was known that the files are locked (the server was started again): the
// server refused it at the door. The unlocking that goes by itself gets a moment, and sends it
// then; else the words come back now, and not after minutes.
let vaultBackT = 0;
function vaultBack() {
  if (vaultBackT) return;
  vaultBackT = setTimeout(() => {
    vaultBackT = 0;
    if (!vaultShut()) return;
    if (vaultAsked) return vaultBack();
    const here = connKey();
    for (const [id, u] of unacked) if (u.conn === here) giveBack(id, vt(vaultWhere()));
  }, 6000);
}

function vaultOnline() {
  vaultAuto = "";
  // What was asked on the line before may have been done, or never have arrived.
  if (vaultAsked) vaultAsked.lost = true;
  vaultSeen = ""; // the server may have been started anew, and needs the key: is it still here?
  invoke("control", { msg: { t: "vault", ask: { op: "get" } } }).catch(() => {});
}
// Another account: nothing of the one before stays, on screen or here.
function vaultForget() {
  if (vault) ownKey("drop").catch(() => {}); // what was shown or typed, and what was asked with it
  vaultWipe();
  vault = null; vaultHave = []; vaultSeen = ""; vaultNote = ""; vaultNoteErr = false; vaultAsked = null; vaultDraft = null; vaultTyped = ""; vaultAuto = "";
  vaultDraw();
}
// Whether a first encryption may be asked for: for this account, and by what is known now.
const vaultMay = () => !!vault && vault.phase === "off" && vault.offered === true;
// Asked after every wait: whether the account it was begun for is still the one in use. What was
// found or typed for one is never written to, or asked for, another.
const vaultStill = () => { const turn = acctTurn, who = vault && vault.member; return () => turn === acctTurn && !!vault && vault.member === who; };
// The keys kept here for the version that counts: the one used first, and those put aside.
const vaultKeys = () => (vault ? vaultHave.filter((n) => n % 65536 === vault.version).length : 0);
// What is kept here. `vaultBlind`: it could not be read, which is not the same as nothing.
let vaultBlind = false;
// Null when another account came into use meanwhile: then it says nothing about that one.
async function vaultLook(v) {
  const here = vaultStill();
  if (v.phase === "off" && !v.offered && !(activeConn() || {}).ownKey) { vaultBlind = false; return []; }
  try {
    const have = await ownKey("have"); if (!here()) return null;
    vaultBlind = false; return have || [];
  } catch { if (!here()) return null; vaultBlind = true; return vaultHave; }
}
// That a key of this account is, or may soon be, on this computer: written down with the
// connection before anything is kept, and taken away only when it is known that there is none.
function vaultMark(who) {
  const c = activeConn();
  if (!c || c.ownKey === who) return;
  if (who) c.ownKey = who; else delete c.ownKey;
  savePrefs();
}
// Open, but the key that counts is not on this computer (any more): after the next start of the
// server nothing can be backed up or unlocked from here. Said only by what was looked up for the
// version there is now, and never while something is under way.
let vaultSeen = "";
const vaultAt = (v) => `${v.member}|${v.version}|${v.phase}`;
const vaultNoKey = () => !!vault && vault.phase === "open" && !!vault.known && !vaultAsked && vaultSeen === vaultAt(vault) && (!vaultHas() || vaultBlind);
function vaultFound(v, have) { vaultHave = have; vaultSeen = vaultAt(v); }
function vaultDraw() {
  const b = E("snav").querySelector("button[data-tab='security']");
  if (b) { b.hidden = !vault || (vault.phase === "off" && !vault.offered); }
  let bar = E("vaultbar");
  if (!bar) {
    bar = el("div", "locked", "<b></b> <button type='button' class='primary'></button>"); bar.id = "vaultbar";
    bar.querySelector("button").addEventListener("click", () => openSettings("security"));
    E("locked").after(bar);
  }
  const lost = vaultNoKey();
  bar.classList.toggle("show", vaultShut() || lost);
  if (vaultShut() || lost) {
    bar.querySelector("b").textContent = vt(lost ? (vaultBlind ? "barBlind" : "barLost") : vaultWhere());
    bar.querySelector("button").textContent = vt("barGo");
  }
  if (settingsOpen && currentTab === "security") renderSettingsSoft();
}
function vaultSay(text, err = false) { vaultNote = text; vaultNoteErr = err; vaultDraw(); }

// Ask the server, through the program where a key is needed. One thing at a time.
async function vaultAsk(op, how, more = {}) {
  if (vaultAsked) return;
  if (!online) return vaultSay(vt("offline"), true);
  const mine = { id: vaultId(), op, how, acct: acctTurn, ...more }; vaultAsked = mine;
  vaultSay(op === "prove" && !more.code ? "" : vt("busy"));
  try { await how(mine.id); } catch (e) {
    if (vaultAsked !== mine) return;
    vaultAsked = null;
    if (op === "code_commit") return vaultUndoCode(e);
    // Refused before it was sent, and no code was typed: the key may have gone meanwhile.
    if (!more.code && (op === "prove" || op === "unlock")) {
      const v = vault, have = await vaultLook(v); if (!have) return;
      vaultFound(v, have);
      if (vaultAsked) return;
    }
    vaultSay(vaultWhy(e), true);
  }
}
// A new code that cannot count: all of it is taken back, and the old one goes on.
function vaultUndoCode(e) {
  const after = vaultWhy(e); vaultDraft = null;
  return vaultAsk("code_cancel", vaultPlain({ op: "code_cancel" }), { after });
}
const vaultUnlock = ({ code, older }) => vaultAsk("unlock", (id) => ownKey("unlock", { id, version: vault.version, code, older }), { code: !!code, typed: code });
const vaultPlain = (ask) => (id) => invoke("control", { msg: { t: "vault", id, ask } });

async function onVault(kind, text) {
  let v = {}; try { v = JSON.parse(text); } catch {}
  if (kind === "vault_error") {
    if (vaultAsked && (!v.id || v.id === vaultAsked.id)) { ownKey("reject", { id: vaultAsked.id }).catch(() => {}); vaultAsked = null; vaultSay(vaultWhy(v.error || ""), true); }
    return;
  }
  const acct = acctTurn, fresh = !vault || vault.member !== v.member, shut = !fresh && vaultShut();
  vault = v;
  const still = vaultStill();
  if (shut && !vaultShut()) vaultFree();
  if (vaultShut() && unacked.size) vaultBack();
  if (fresh || !vaultHas() || vaultSeen !== vaultAt(v)) {
    const have = await vaultLook(v);
    if (!have) return;
    vaultFound(v, have);
  }
  const a = v.asked || {}, mine = vaultAsked;
  if (mine && mine.acct === acct && a.id === mine.id && a.done) {
    vaultAsked = null; vaultSeen = ""; // a typed code is kept only now: looked up again below
    try { await vaultAnswered(mine, a.error); } catch (e) { if (still()) vaultSay(vaultWhy(e), true); }
    if (!still()) return;
    const have = await vaultLook(v); if (!have) return;
    vaultFound(v, have);
  }
  // Which account's key is here: asked when it is removed, whichever account is in use then.
  if (vaultHave.length) vaultMark(v.member); else if (!vaultBlind && !vaultAsked) vaultMark(undefined);
  // Asked before the line broke, and the server knows nothing of it: gone by what is now. A code
  // that was typed counts for nothing then; the keys kept here are tried below.
  if (vaultAsked && vaultAsked.lost && vaultAsked.acct === acct && a.id !== vaultAsked.id && (!a.op || a.done)) {
    const was = vaultAsked; vaultAsked = null;
    if (was.code) await ownKey("reject", { id: was.id }).catch(() => {});
    if (!still()) return;
    // Of an encryption both keys stay: it may still come about. The one that counts is proven.
    vaultTyped = "";
    if (["encrypt", "code_begin", "code_commit"].includes(was.op)) { vaultHide(); vaultDraft = null; }
    vaultNote = vt("unsure"); vaultNoteErr = true;
    const have = await vaultLook(v); if (!have) return;
    vaultFound(v, have);
  }
  // Not offered (any more): what was begun for it here goes.
  if (vaultDraft && vaultDraft.for === "on" && !vaultAsked && !vaultMay()) { vaultHide(); vaultDraft = null; vaultTyped = ""; ownKey("drop").catch(() => {}); }
  vaultDraw();
  await vaultByItself();
}

// The account leaves this computer, and its key with it: said, and the customer decides.
async function vaultLeaves(c) {
  if (!c.ownKey) return true;
  // Another connection here is of the same account: the key stays for that one.
  if (prefs.connections.some((x) => x !== c && x.ownKey === c.ownKey)) return true;
  // Something is under way for it, or it is not known yet which key counts: first that.
  if (c === activeConn() && vaultAsked) { tell(vt("leavesWait")); return false; }
  const code = await vaultAskCode(vt("leaves"), vt("leavesGo")); if (!code) return false;
  // Compared and deleted in one, by the program.
  try { await invoke("own_key", { what: "forget_with", member: c.ownKey, code }); return true; }
  catch (e) { const s = String(e); tell(/ownkey: another/.test(s) ? vt("anotherNow") : /ownkey: unsure/.test(s) ? vt("leavesWait") : vaultWhy(e)); return false; }
}

// What was asked for from here is done, or was refused.
async function vaultAnswered(mine, error) {
  const still = vaultStill();
  // Nothing goes on for the account that is in use by then (onVault says nothing of it either).
  const ownKey = async (what, more) => { const r = await vaultKeyFor(what, more); if (!still()) throw new Error("another account is in use"); return r; };
  const wrong = error && /not the recovery code your files/.test(error);
  if (error && mine.code) await ownKey("reject", { id: mine.id });
  if (error) {
    if (mine.op === "encrypt") {
      vaultDraft = null;
      // Only when it surely did not come about does the key of before count again. Else both
      // stay, and which one it is shows when it is proven.
      if (vault.phase === "off") await ownKey("encrypt_failed");
      return vaultSay(vaultWhy(error), true);
    }
    // One of those put aside may be the one: each once.
    const turn = (mine.turn || 0) + 1;
    if (wrong && !mine.code && turn < vaultKeys()) {
      await ownKey("next", { version: vault.version });
      if (!mine.auto || mine.op !== "unlock" || vaultTry()) return vaultAsk(mine.op, mine.how, { auto: mine.auto, turn });
    }
    if (mine.op === "code_begin" || mine.op === "code_commit") return vaultUndoCode(error);
    // The disk is made again from a backup, and there may have been a newer one: theirs to decide.
    const older = mine.op === "unlock" && /^it is not sure that this is the newest backup: (\d{4})(\d\d)(\d\d)-(\d\d)(\d\d)\S* (\S+)$/.exec(error);
    if (older) {
      vaultSay(vaultWhy(error), true);
      const [, y, m, d, h, min, which] = older;
      if (await askConfirm(vt("older", { t: `${y}-${m}-${d} ${h}:${min}` }), vt("olderGo"), true) && still()) return vaultUnlock({ code: mine.typed, older: which });
      return;
    }
    return vaultSay(vaultWhy(error), true);
  }
  switch (mine.op) {
    case "encrypt": await ownKey("keep", { version: 1 }); vaultDraft = null; return vaultSay(vt("doneOn"));
    case "unlock": case "prove":
      vaultMark(vault.member);
      if (mine.code) await ownKey("accept", { id: mine.id }); else await ownKey("keep", { version: vault.version });
      vaultTyped = "";
      return vaultSay(mine.auto ? (mine.op === "unlock" ? vt("auto") : "") : vt("done"));
    case "code_begin":
      // The old code goes only when the new one is known to open all that the old one did.
      return vaultAsk("code_commit", (id) => ownKey("change_kept", { id, version: vault.version, ring: mine.ring, kept: vault.ring || "" }));
    case "code_commit": await ownKey("keep", { version: vault.version }); vaultDraft = null; return vaultSay(vt(vault.old_code_out ? "doneChange" : "soonChange"));
    case "code_cancel": await ownKey("keep", { version: vault.version }); return vaultSay(mine.after || "", !!mine.after);
    case "off": await ownKey("forget"); return vaultSay(vt("doneOff"));
    case "lock": return vaultSay("");
    default: return vaultSay(vt("done"));
  }
}

// Whether it may be unlocked without being asked: three times for one lock within the hour, for
// as long as this app runs. Counted before it is sent: one that breaks the line each time is
// not tried for ever. A server that does not say which lock it is is left to the customer.
function vaultTry(look = false) {
  const lock = vault.lock ? `${vault.member}|${vault.lock}` : "", tried = (vaultFails[lock] || []).filter((at) => Date.now() - at < 3600e3);
  if (!lock || tried.length >= 3) return false;
  if (!look) vaultFails[lock] = [...tried, Date.now()];
  return true;
}

// Without being asked, and once for each time it is connected: unlock after the server was
// started again (never what the customer locked), and show the key where it is wanted.
async function vaultByItself() {
  const v = vault;
  if (!v || vaultAsked || vaultDraft || !online || !vaultHas() || vaultBlind) return;
  const what = v.phase === "locked" && !v.by_hand && !v.lost && vaultTry(true) ? "unlock" : v.phase === "open" && (!v.known || v.wants_key || (vaultHave.length > 1 && !v.next)) ? "prove" : "";
  if (what && vaultAuto !== `${what}|${v.version}|${v.gen}`) {
    vaultAuto = `${what}|${v.version}|${v.gen}`;
    if (what === "unlock") vaultTry();
    return vaultAsk(what, (id) => ownKey(what, { id, version: v.version, auto: v.gen }), { auto: true });
  }
  // A change of the code that was cut off here: it is not known any more what was shown.
  if (v.phase === "open" && v.known && v.next && (!v.asked || v.asked.done) && vaultHave.includes(v.next) && vaultAuto !== "cancel") {
    vaultAuto = "cancel";
    return vaultAsk("code_cancel", vaultPlain({ op: "code_cancel" }));
  }
}

// ---- the tab -------------------------------------------------------------------------
function vaultButton(label, cls, f) {
  const b = el("button", cls || "ghost", ""); b.type = "button"; b.textContent = label; b.disabled = !!vaultAsked;
  b.addEventListener("click", f); return b;
}
const vaultPara = (p, text, cls = "") => { const d = el("p", cls, ""); d.textContent = text; p.appendChild(d); return d; };
function vaultCode(p, label, f) {
  const box = el("div", "vcode", ""), inp = el("textarea", "", ""); inp.rows = 3; inp.placeholder = vt("codePh"); inp.value = vaultTyped; inp.spellcheck = false;
  inp.autocapitalize = "off"; inp.autocomplete = "off";
  const go = vaultButton(label, "primary", () => f(vaultTyped)); go.disabled = !vaultTyped.trim() || !!vaultAsked;
  inp.addEventListener("input", () => { vaultTyped = inp.value; go.disabled = !vaultTyped.trim() || !!vaultAsked; });
  box.append(inp, go); p.appendChild(box); return box;
}
async function vaultLocked(without) {
  const still = vaultStill();
  if (!(await askConfirm(vt(without ? "withoutAsk" : "lockAsk"), vt(without ? "without" : "lock"), true)) || !still()) return;
  vaultAsk("lock", vaultPlain({ op: "lock", without_backup: without }));
}

function securityTab(p) {
  const h = el("h2", "", ""); h.textContent = vt("title"); p.appendChild(h);
  if (vaultNote) { const n = el("div", vaultNoteErr ? "note err" : "note", ""); n.textContent = vaultNote; p.appendChild(n); }
  if (!vault) { vaultPara(p, vt(online ? "loading" : "offline"), "hint"); if (online) vaultOnline(); return; }
  if (vaultDraft && (vaultDraft.for !== "on" || vaultMay() || vaultAsked)) return vaultSteps(p);
  const v = vault;
  switch (v.phase) {
    case "off": {
      if (!vaultMay()) return void vaultPara(p, vt("notHere"), "hint");
      vaultPara(p, vt("isOff"), "hint");
      p.appendChild(vaultButton(vt("on"), "primary", () => { vaultNote = ""; vaultDraft = { for: "on", step: 1 }; renderSettings(); }));
      vaultPara(p, vt("always"), "hint"); return;
    }
    case "moving": case "leaving": case "closing": case "opening": case "deleting": vaultPara(p, vt(v.phase)); return;
    case "left": vaultPara(p, vt("leaving")); return;
    case "locked":
      vaultPara(p, vt("locked")); vaultPara(p, vt("lockedD"), "hint");
      if (v.lost) vaultPara(p, vt("lost"));
      if (vaultHas()) p.appendChild(vaultButton(vt("unlock"), "primary", () => vaultUnlock({})));
      else vaultPara(p, vt("noKey"), "hint");
      vaultCode(p, vt("unlockCode"), (code) => vaultUnlock({ code }));
      return;
    case "stuck":
      vaultPara(p, vt("stuck")); vaultPara(p, vt("stuckD", { why: v.known ? serverText(v.why || "") : "…" }), "hint");
      if (!v.known) return;
      p.appendChild(vaultButton(vt("retry"), "primary", () => vaultAsk("lock", vaultPlain({ op: "lock", without_backup: false }))));
      if (v.no_backup) p.appendChild(vaultButton(vt("without"), "", () => vaultLocked(true)));
      return;
  }
  const show = () => vaultCode(p, vt("prove"), (code) => vaultAsk("prove", (id) => ownKey("prove", { id, version: v.version, code }), { code: true }));
  if (!v.known) { vaultPara(p, vt("needCode")); show(); return; }
  vaultPara(p, vt("open"));
  if (vaultNoKey()) { vaultPara(p, vt(vaultBlind ? "blindD" : "lostD") + (v.wants_key ? " " + vt("lostNow") : ""), "note err"); show(); }
  if (v.clearing) vaultPara(p, vt("clearing"), "hint");
  const when = el("span", "", ""); when.textContent = v.backup_at ? new Date(v.backup_at * 1000).toLocaleString(locale()) : vt("noBackup");
  p.appendChild(row(vt("backup"), "", when));
  p.appendChild(row(vt("lock"), vt("lockD"), vaultButton(vt("lock"), "", () => vaultLocked(false))));
  p.appendChild(row(vt("test"), vt("testD"), vaultButton(vt("test"), "", vaultTest)));
  p.appendChild(row(vt("change"), vt("changeD"), vaultButton(vt("change"), "", () => { vaultNote = ""; vaultDraft = { for: "change", step: 2 }; vaultNew(); })));
  p.appendChild(row(vt("devices"), vt("devicesD"), el("span", "", "")));
  for (const d of v.devices || []) {
    const c = el("div", "row", ""), s = el("span", "hint", "");
    const may = d.kind !== "computer";
    s.textContent = d.this ? vt("here") : d.in ? vt("in") : may ? "" : vt("needsCode"); c.appendChild(s);
    if (!d.this && (d.in || may)) c.appendChild(vaultButton(vt(d.in ? "deny" : "allow"), "", () => vaultAsk("allow", vaultPlain({ op: "allow", id: d.id, yes: !d.in }))));
    p.appendChild(row(d.name || vt(d.kind), vt(d.kind), c));
  }
  p.appendChild(row(vt("off"), vt("offD"), vaultButton(vt("off"), "", vaultOff)));
  vaultPara(p, vt("always"), "hint");
}

async function vaultAskCode(title, go) {
  const inp = el("textarea", "", ""); inp.rows = 3; inp.placeholder = vt("codePh"); inp.spellcheck = false;
  const ok = await dialog(title, inp, [[vt("back"), "ghost", false], [go || t("dlg.ok"), go ? "danger" : "primary", true]]);
  return ok ? inp.value : null;
}
async function vaultTest() {
  const still = vaultStill(), code = await vaultAskCode(vt("test")); if (!code || !still()) return;
  ownKey("check", { version: vault.version, code }).then(() => { if (still()) vaultSay(vt("testOk")); }, (e) => { if (still()) vaultSay(vaultWhy(e), true); });
}
async function vaultOff() {
  const still = vaultStill(), code = await vaultAskCode(vt("offAsk")); if (!code || !still()) return;
  vaultAsk("off", (id) => ownKey("off", { id, version: vault.version, code }), { code: true });
}

// A new key: its code is shown now, and only now.
async function vaultNew() {
  const d = vaultDraft, acct = acctTurn;
  if (d.for === "on" && !vaultMay()) return vaultDrop();
  Object.assign(d, { step: 2, code: "", k1: false, k2: false }); vaultTyped = "";
  try { const code = await ownKey("new"); if (vaultDraft !== d || acct !== acctTurn) return; d.code = code; vaultNote = ""; }
  catch (e) { if (vaultDraft === d) { vaultNote = vaultWhy(e); vaultNoteErr = true; } }
  if (settingsOpen && currentTab === "security") renderSettings();
}
// It leaves this page, and the clipboard if it is still what is there: the program looks, and
// touches nothing else. When it cannot look, the customer is told.
function vaultHide() {
  if (vaultDraft) vaultDraft.code = "";
  const was = vaultCopied; vaultCopied = "";
  return vaultUnclip(was);
}
async function vaultUnclip(was) {
  if (!was) return;
  const gone = await invoke("own_key", { what: "unclip", member: "", code: was }).catch(() => false);
  if (!gone) tell(vt("clip"));
}
// Nothing that was shown or typed stays, neither here nor in a window that is only hidden.
function vaultWipe() {
  vaultHide(); vaultTyped = "";
  if (currentTab === "security") E("spane").replaceChildren();
}
// The tab, the settings or the account are left. What is only half entered starts anew; what
// was asked of the server goes on, and is not forgotten.
function vaultAway() {
  if (currentTab !== "security") return;
  vaultWipe();
  if (vaultDraft && !vaultAsked) { vaultDraft = null; ownKey("drop").catch(() => {}); }
}
function vaultDrop() { vaultHide(); vaultDraft = null; vaultTyped = ""; vaultNote = ""; ownKey("drop").catch(() => {}); renderSettings(); }

function vaultSteps(p) {
  const d = vaultDraft, bar = el("div", "row", "");
  const head = (k) => { const h = el("h3", "", ""); h.textContent = vt(k); p.appendChild(h); };
  if (d.step === 1) {
    head("s1");
    for (const n of [1, 2, 3, 4, 5]) { const x = el("p", "", "<b></b> <span></span>"); x.querySelector("b").textContent = vt(`s${n}a`); x.querySelector("span").textContent = vt(`s${n}b`); p.appendChild(x); }
    bar.append(vaultButton(vt("cancel"), "", vaultDrop), vaultButton(vt("next"), "primary", vaultNew));
  } else if (d.step === 2) {
    head("c1"); vaultPara(p, vt("c1d"));
    const c = el("pre", "vshow", ""); c.textContent = d.code || vt("loading"); p.appendChild(c);
    const copy = vaultButton(vt("copy"), "", async () => {
      const code = d.code;
      try { await navigator.clipboard.writeText(code); } catch (e) { return vaultSay(String(e), true); }
      if (vaultDraft !== d || d.code !== code) return vaultUnclip(code); // left meanwhile: only this one goes
      vaultCopied = code;
      copy.textContent = vt("copied");
    });
    const save = vaultButton(vt("save"), "", () => invoke("save_text", { name: vt("file") + ".txt", text: `${vt("fileText")}\n\n${d.code}\n` }).catch((e) => vaultSay(String(e), true)));
    const ok = vaultButton(vt("saved"), "primary", async () => { d.step = 3; await vaultHide(); renderSettings(); });
    for (const b of [copy, save, ok]) b.disabled = !d.code;
    bar.append(copy, save, vaultButton(vt("back"), "", vaultDrop), ok);
  } else if (d.step === 3) {
    head("c2"); vaultPara(p, vt("c2d"));
    vaultCode(p, vt("check"), async (code) => {
      try { await ownKey("typed", { code }); if (vaultDraft !== d) return; d.step = 4; vaultTyped = ""; vaultNote = ""; }
      catch (e) { if (vaultDraft !== d) return; vaultNote = vaultWhy(e); vaultNoteErr = true; }
      renderSettings();
    });
    bar.append(vaultButton(vt("again"), "", vaultNew), vaultButton(vt("back"), "", vaultDrop));
  } else {
    head("c3");
    const go = vaultButton(vt(d.for === "on" ? "go" : "goChange"), "primary", vaultGo);
    const see = () => { go.disabled = !d.k1 || !d.k2 || !!vaultAsked; };
    for (const k of ["k1", "k2"]) {
      const l = el("label", "row", "<input type='checkbox'> <span></span>"); l.querySelector("span").textContent = vt(k);
      const i = l.querySelector("input"); i.checked = d[k]; i.disabled = !!vaultAsked; i.addEventListener("change", () => { d[k] = i.checked; see(); });
      p.appendChild(l);
    }
    see(); bar.append(vaultButton(vt("back"), "", vaultDrop), go);
  }
  p.appendChild(bar);
}
function vaultGo() {
  const d = vaultDraft;
  if (!d || d.step !== 4 || !d.k1 || !d.k2) return;
  if (d.for === "on" && !vaultMay()) return vaultDrop();
  // Marked right before the key is written, and not when nothing can be asked now.
  if (d.for === "on") return vaultAsk("encrypt", (id) => { vaultMark(vault.member); return ownKey("encrypt", { id }); });
  const ring = vault.ring || null;
  vaultAsk("code_begin", (id) => ownKey("change", { id, version: vault.version, ring }), { ring });
}
vaultDraw(); // hidden until the server has said that it is there
