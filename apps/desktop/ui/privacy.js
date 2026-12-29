// The privacy notice (GDPR): shown before anything else on first start and whenever its
// version changes. Declining closes the app at once; nothing connects before it is
// accepted. It can be read again from the settings.
const PRIVACY_VERSION = "2026-12-29";
const PRIVACY = {
  "fr": {
    "title": "Confidentialité et données personnelles",
    "lead": "Avant d'utiliser C2 Cloud, lisez comment vos données sont traitées, conformément au Règlement général sur la protection des données (RGPD, UE 2016/679).",
    "sections": [
      [
        "Responsable du traitement",
        "C2LY, qui exploite C2 Cloud et vous a remis votre invitation. Pour toute question ou demande, écrivez au contact indiqué avec votre invitation."
      ],
      [
        "Version de test",
        "C2 Cloud est en phase de test. Il peut contenir des erreurs, changer ou être interrompu à tout moment ; gardez votre propre copie de tout ce dont la perte vous causerait un préjudice."
      ],
      [
        "Données traitées",
        "• Le nom donné à la création de votre compte, l'identifiant et le nom de vos ordinateurs, les heures de connexion et l'adresse IP de connexion.\n• Votre connexion à Claude (ou à ChatGPT, Gemini) : vous vous connectez à votre propre compte dans votre conteneur. Cette connexion est conservée dans votre conteneur, sur le serveur, pour que les tâches continuent quand votre ordinateur est éteint ; elle est exclue des sauvegardes du serveur et vous pouvez vous déconnecter à tout moment.\n• Vos conversations avec Claude, les fichiers que vous envoyez et ceux que Claude produit, dans votre conteneur sur le serveur.\n• Quand vous demandez une tâche sur votre propre ordinateur : les fichiers, résultats de commandes, pages web et captures d'écran que Claude y lit pour cette tâche.\n• Votre consommation (requêtes, tokens, coût estimé).\n• Les messages refusés par les règles d'utilisation (un court extrait est conservé comme preuve)."
      ],
      [
        "Finalités et base légale",
        "Fournir le service auquel vous avez souscrit, en assurer la sécurité et prévenir les abus. Base légale : l'exécution du contrat conclu avec vous et l'intérêt légitime de C2LY à sécuriser le service (RGPD art. 6.1 b et f)."
      ],
      [
        "Ce que l'exploitant peut voir",
        "Les administrateurs de C2LY ont techniquement accès à vos conversations et aux fichiers de votre conteneur tant qu'ils sont sur le serveur, à votre consommation, à vos ordinateurs et aux messages refusés. Ils peuvent suspendre ou fermer votre compte."
      ],
      [
        "Destinataires et transferts",
        "Votre conteneur, vos conversations et vos fichiers sont sur un serveur d'OVHcloud, dans la région choisie à la commande : France (UE), Canada ou Singapour. Avec le Canada ou Singapour, ils sont donc stockés hors de l'UE. Quelle que soit la région, des sauvegardes de sécurité sont aussi conservées en France. Vos conversations sont transmises à l'assistant que vous choisissez, avec votre propre compte et selon les conditions qui vous lient à lui : Anthropic (Claude), OpenAI (ChatGPT) ou Google (Gemini) ; ils peuvent les traiter hors de l'UE, notamment aux États-Unis. Vos données ne sont ni vendues ni utilisées à des fins publicitaires."
      ],
      [
        "Durée de conservation",
        "Une conversation restée sans activité (une heure par défaut) est déplacée sur votre ordinateur, puis effacée du serveur dès que votre ordinateur a confirmé l'avoir reçue en entier ; vous pouvez désactiver ce déplacement dans les réglages, et les conversations restent alors sur le serveur jusqu'à ce que vous les supprimiez. Les fichiers de votre conteneur y restent jusqu'à ce que vous les supprimiez ou que votre compte soit fermé. Des sauvegardes quotidiennes du serveur, quand elles sont activées, seule la plus récente est gardée ; vos conversations sont en outre sauvegardées automatiquement chaque jour sur votre propre ordinateur. Les relevés de consommation et d'infractions peuvent être conservés comme justificatifs pendant la durée nécessaire à C2LY."
      ],
      [
        "Vos droits",
        "Vous pouvez demander à C2LY l'accès à vos données, leur rectification, leur effacement, la limitation du traitement, vous y opposer, et demander leur portabilité. Vous pouvez aussi introduire une réclamation auprès de la CNIL (www.cnil.fr) ou de l'autorité de contrôle de votre pays."
      ],
      [
        "Sur votre ordinateur",
        "C2 Cloud conserve localement vos préférences, les conversations déplacées sur cet ordinateur (dans le dossier de données de l'application) et une clé d'appareil dans le trousseau du système. Claude n'agit sur votre ordinateur que pour les conversations que vous y placez, ou lorsqu'une tâche du conteneur le demande, dans les dossiers et selon les autorisations que vous accordez."
      ]
    ],
    "must": "Si vous refusez, C2 Cloud se ferme et ne peut pas être utilisé.",
    "accept": "J'ai lu et j'accepte",
    "decline": "Je refuse et je quitte",
    "close": "Fermer",
    "version": "Version du {v}"
  },
  "zh": {
    "title": "隐私与个人数据",
    "lead": "使用 C2 Cloud 之前，请阅读我们如何依照欧盟《通用数据保护条例》（GDPR，EU 2016/679）处理你的数据。",
    "sections": [
      [
        "数据控制者",
        "C2LY（C2 Cloud 的运营方，也是给你邀请码的一方）。有任何问题或请求，请联系邀请你时留下的联系方式。"
      ],
      [
        "测试版本",
        "C2 Cloud 还在测试阶段。软件可能有错误，随时可能变更或停止服务；一旦丢失会给你造成损失的东西，请自己留一份。"
      ],
      [
        "处理哪些数据",
        "• 开通账号时填写的名字、你电脑的标识和名称、连接时间和连接 IP 地址。\n• 你的 Claude（或 ChatGPT、Gemini）登录：你在自己的容器里登录自己的账号。登录信息保存在服务器上你的容器里，这样电脑关机后任务还能继续；它不进入服务器的备份，你可以随时退出登录。\n• 你和 Claude 的对话、你发上来的文件和 Claude 生成的文件，都在服务器上你的容器里。\n• 当你让任务在自己电脑上做时：Claude 为这个任务在你电脑上读取的文件、命令结果、网页内容和屏幕截图。\n• 你的用量（请求次数、token、估算费用）。\n• 被使用规则拦截的消息（保留一小段摘录作为证据）。"
      ],
      [
        "目的与法律依据",
        "提供你订购的服务、保障安全、防止滥用。法律依据：履行与你订立的合同，以及 C2LY 保障服务安全的正当利益（GDPR 第 6.1 条 b、f 项）。"
      ],
      [
        "运营方能看到什么",
        "对话和容器里的文件还在服务器上时，C2LY 的管理员在技术上可以查看它们，也能看到你的用量、你的电脑和被拦截的消息。管理员可以暂停或关闭你的账号。"
      ],
      [
        "接收方与跨境传输",
        "你的容器、对话和文件存放在 OVHcloud 的服务器上，位于你下单时选的服务区：法国（欧盟境内）、加拿大或新加坡。选加拿大或新加坡的，数据就存放在欧盟以外。无论选哪个服务区，安全备份都会另存一份在法国。对话内容用你自己的账号发送给你选的助手：Anthropic（Claude）、OpenAI（ChatGPT）或 Google（Gemini），适用你与它们之间的条款；它们可能在欧盟以外（包括美国）处理这些内容。你的数据不会被出售，也不会用于广告。"
      ],
      [
        "保存期限",
        "一段时间没用的对话（默认一小时）会移到你的电脑上，等你的电脑确认完整收到后，再从服务器上清除；你可以在设置里关掉自动移动，那样对话会留在服务器上，直到你删除。容器里的文件一直保留，直到你删除或账号关闭。服务器的每日备份（开启时）只保留最新一份；你的对话每天还会自动备份到你自己的电脑上。用量和违规记录可能作为凭证，在 C2LY 需要的期限内保留。"
      ],
      [
        "你的权利",
        "你可以向 C2LY 要求查阅、更正、删除你的数据，限制或反对处理，以及数据可携带。你也可以向法国数据保护机构 CNIL（www.cnil.fr）或你所在国家的监管机构投诉。"
      ],
      [
        "你电脑上的数据",
        "C2 Cloud 在本机保存你的偏好设置、移到这台电脑上的对话（在应用的数据文件夹里），并把设备密钥存在系统钥匙串里。只有你放在这台电脑上的对话，或者容器里的任务需要时，Claude 才会操作你的电脑，而且只在你允许的文件夹和权限范围内。"
      ]
    ],
    "must": "如果不同意，C2 Cloud 会立即退出，无法使用。",
    "accept": "我已阅读并同意",
    "decline": "不同意并退出",
    "close": "关闭",
    "version": "版本 {v}"
  },
  "en": {
    "title": "Privacy and personal data",
    "lead": "Before using C2 Cloud, please read how your data is processed, in line with the EU General Data Protection Regulation (GDPR, EU 2016/679).",
    "sections": [
      [
        "Data controller",
        "C2LY, which runs C2 Cloud and gave you your invitation. For any question or request, write to the contact given with your invitation."
      ],
      [
        "Test version",
        "C2 Cloud is being tested. It may contain errors, change or stop at any time; keep your own copy of anything whose loss would harm you."
      ],
      [
        "What is processed",
        "• The name given when your account was made, the identifier and name of your computers, connection times and the IP address you connect from.\n• Your Claude (or ChatGPT, Gemini) sign-in: you sign in to your own account inside your container. The sign-in is kept in your container on the server, so that tasks go on while your computer is off; it is left out of the server's backups, and you can sign out at any time.\n• Your conversations with Claude, the files you send and the files Claude makes, in your container on the server.\n• When you ask for a task on your own computer: the files, command results, web pages and screenshots Claude reads there for that task.\n• Your usage (requests, tokens, estimated cost).\n• Messages stopped by the rules of use (a short excerpt is kept as evidence)."
      ],
      [
        "Purposes and legal basis",
        "Providing the service you signed up for, keeping it secure and preventing abuse. Legal basis: performance of the contract with you and C2LY's legitimate interest in the security of the service (GDPR art. 6.1 b and f)."
      ],
      [
        "What the operator can see",
        "While they are on the server, C2LY's administrators technically have access to your conversations and to the files in your container, and to your usage, your computers and the messages that were stopped. They can suspend or close your account."
      ],
      [
        "Recipients and transfers",
        "Your container, conversations and files are on an OVHcloud server in the region chosen with the order: France (EU), Canada or Singapore. With Canada or Singapore they are therefore stored outside the EU. Whatever the region, safety backups are also kept in France. Your conversations are sent to the assistant you choose, with your own account and under the terms between you and it: Anthropic (Claude), OpenAI (ChatGPT) or Google (Gemini); they may process them outside the EU, including in the United States. Your data is not sold and not used for advertising."
      ],
      [
        "Retention",
        "A conversation left unused (one hour by default) is moved to your computer, then erased from the server once your computer has confirmed it holds all of it; you can turn this off in the settings, and conversations then stay on the server until you delete them. The files in your container stay until you delete them or your account is closed. Of the server's daily backups, when they are on, only the newest is kept; your conversations are also backed up automatically to your own computer every day. Usage and violation records may be kept as evidence for as long as C2LY needs them."
      ],
      [
        "Your rights",
        "You can ask C2LY for access to your data, its correction or erasure, restriction of or objection to processing, and data portability. You can also lodge a complaint with the French data protection authority CNIL (www.cnil.fr) or your national supervisory authority."
      ],
      [
        "On your computer",
        "C2 Cloud keeps your preferences, the conversations moved to this computer (in the application's data folder) and a device key in the system keychain. Claude acts on your computer only for the conversations you place there, or when a task in the container asks for it, within the folders and permissions you allow."
      ]
    ],
    "must": "If you decline, C2 Cloud closes and cannot be used.",
    "accept": "I have read and accept",
    "decline": "Decline and quit",
    "close": "Close",
    "version": "Version {v}"
  }
};

function privacyAccepted() {
  try { return localStorage.getItem("c2ly-privacy") === PRIVACY_VERSION; } catch { return false; }
}

// Show the notice. `onAccept` given: it must be accepted (declining quits); without it,
// it is only shown again for reading.
function showPrivacy(lang, onAccept) {
  let cur = PRIVACY[lang] ? lang : "fr";
  const back = document.createElement("div");
  back.className = "privback";
  const draw = () => {
    const p = PRIVACY[cur];
    const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
    back.innerHTML = `<div class="priv" role="dialog" aria-modal="true">
      <div class="privlangs">${["fr", "zh", "en"].map((l) => `<button type="button" data-l="${l}" class="${l === cur ? "on" : ""}">${{ fr: "Français", zh: "中文", en: "English" }[l]}</button>`).join("")}</div>
      <h2>${esc(p.title)}</h2><p class="privlead">${esc(p.lead)}</p>
      <div class="privbody">${p.sections.map(([h, b]) => `<h3>${esc(h)}</h3><p>${esc(b).replace(/\n/g, "<br>")}</p>`).join("")}
        <p class="privver">${esc(p.version.replace("{v}", PRIVACY_VERSION))}</p></div>
      ${onAccept ? `<p class="privmust">${esc(p.must)}</p>` : ""}
      <div class="privacts">${onAccept
        ? `<button type="button" class="privno">${esc(p.decline)}</button><button type="button" class="privyes">${esc(p.accept)}</button>`
        : `<button type="button" class="privyes">${esc(p.close)}</button>`}</div></div>`;
    back.querySelectorAll(".privlangs button").forEach((b) => b.addEventListener("click", () => { cur = b.dataset.l; draw(); }));
    back.querySelector(".privyes").addEventListener("click", () => {
      if (onAccept) { try { localStorage.setItem("c2ly-privacy", PRIVACY_VERSION); localStorage.setItem("c2ly-privacy-at", new Date().toISOString()); } catch {} }
      back.remove();
      if (onAccept) onAccept(cur);
    });
    const no = back.querySelector(".privno");
    if (no) no.addEventListener("click", () => {
      window.__TAURI__.core.invoke("quit_app").catch(() => window.close());
    });
  };
  draw();
  document.body.appendChild(back);
}

// Run `start` once the current notice is accepted.
function privacyGate(lang, start) {
  if (privacyAccepted()) start();
  else showPrivacy(lang, start);
}
