'use strict';
// PhoneBox interface translations for the Gitea widget and its settings (docs/GITEA.md). See docs/DEVELOPMENT.md for the
// locale checks.
// Loads after locale-zz-night.js and uses its deep merge (check-release.py parses the literal below).
window.PhoneBoxLocaleData = Object.assign(pbNightMerge(window.PhoneBoxLocaleData || {}, {
  "en": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Connect Gitea (for the Gitea widget)",
      "s.gitea.hint": "Read-only: the agent reads your pull requests every 5 minutes, only while a Gitea widget is on an enabled page, and never changes anything. Paste the server's address and an access token: it is write-only, stays on this computer and goes only to that server, never to the phone or the log. Step by step: docs/GITEA.md.",
      "s.gitea.host": "Server address",
      "s.gitea.token": "Access token",
      "s.gitea.removeToken": "Remove the saved token",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "Turn on Gitea in Settings › General"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md)."
    }
  },
  "tr": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Gitea'yı bağla (Gitea widget'ı için)",
      "s.gitea.hint": "Salt okunur: ajan pull request'lerinizi 5 dakikada bir, yalnızca bir Gitea widget'ı etkin bir sayfada olduğunda okur ve hiçbir şeyi değiştirmez. Sunucunun adresini ve bir erişim token'ı yapıştırın: token yalnızca yazılabilir, bu bilgisayarda kalır ve yalnızca o sunucuya gider, telefona ya da günlüğe asla gitmez. Adım adım: docs/GITEA.md.",
      "s.gitea.host": "Sunucu adresi",
      "s.gitea.token": "Erişim token'ı",
      "s.gitea.removeToken": "Kayıtlı token'ı kaldır",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "Ayarlar › Genel'den Gitea'yı açın"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "İnceleme istekleri, CI durumuyla pull request'leriniz ve kendi Gitea sunucunuzun okunmamış bildirimleri (salt okunur; bir sunucu adresi ve erişim token'ı gerekir, bkz. docs/GITEA.md)."
    }
  },
  "de": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Gitea verbinden (für das Gitea-Widget)",
      "s.gitea.hint": "Nur lesend: Der Agent liest alle 5 Minuten deine Pull-Anfragen, nur solange ein Gitea-Widget auf einer aktiven Seite ist, und ändert nie etwas. Füge die Adresse des Servers und ein Zugriffstoken ein: Das Token kann nur geschrieben werden, bleibt auf diesem Computer und geht nur an diesen Server, nie ans Telefon oder ins Protokoll. Schritt für Schritt: docs/GITEA.md.",
      "s.gitea.host": "Serveradresse",
      "s.gitea.token": "Zugriffstoken",
      "s.gitea.removeToken": "Gespeichertes Token entfernen",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "Schalte Gitea unter Einstellungen › Allgemein ein"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "Überprüfungsanfragen, deine Pull-Anfragen mit CI und die ungelesenen Benachrichtigungen deines eigenen Gitea-Servers (nur lesend; braucht eine Serveradresse und ein Zugriffstoken, siehe docs/GITEA.md)."
    }
  },
  "fr": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Connecter Gitea (pour le widget Gitea)",
      "s.gitea.hint": "Lecture seule : l'agent lit vos pull requests toutes les 5 minutes, uniquement tant qu'un widget Gitea est sur une page activée, et ne modifie rien. Collez l'adresse du serveur et un jeton d'accès : le jeton est en écriture seule, reste sur cet ordinateur et n'est envoyé qu'à ce serveur, jamais au téléphone ni au journal. Pas à pas : docs/GITEA.md.",
      "s.gitea.host": "Adresse du serveur",
      "s.gitea.token": "Jeton d'accès",
      "s.gitea.removeToken": "Supprimer le jeton enregistré",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "Activez Gitea dans Réglages › Général"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "Demandes de relecture, vos pull requests avec CI et les notifications non lues de votre propre serveur Gitea (lecture seule ; demande une adresse de serveur et un jeton d'accès, voir docs/GITEA.md)."
    }
  },
  "es": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Conectar Gitea (para el widget de Gitea)",
      "s.gitea.hint": "Solo lectura: el agente lee tus pull requests cada 5 minutos, solo mientras un widget de Gitea esté en una página activada, y nunca cambia nada. Pega la dirección del servidor y un token de acceso: el token es de solo escritura, se queda en este ordenador y solo se envía a ese servidor, nunca al teléfono ni al registro. Paso a paso: docs/GITEA.md.",
      "s.gitea.host": "Dirección del servidor",
      "s.gitea.token": "Token de acceso",
      "s.gitea.removeToken": "Quitar el token guardado",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "Activa Gitea en Ajustes › General"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "Solicitudes de revisión, tus pull requests con CI y las notificaciones sin leer de tu propio servidor Gitea (solo lectura; necesita una dirección de servidor y un token de acceso, consulta docs/GITEA.md)."
    }
  },
  "it": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Collega Gitea (per il widget Gitea)",
      "s.gitea.hint": "Solo lettura: l'agente legge le tue richieste pull ogni 5 minuti, solo mentre un widget Gitea è su una pagina attiva, e non cambia mai nulla. Incolla l'indirizzo del server e un token di accesso: il token è di sola scrittura, resta su questo computer e viene inviato solo a quel server, mai al telefono o al log. Passo passo: docs/GITEA.md.",
      "s.gitea.host": "Indirizzo del server",
      "s.gitea.token": "Token di accesso",
      "s.gitea.removeToken": "Rimuovi il token salvato",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "Attiva Gitea in Impostazioni › Generali"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "Richieste di revisione, le tue richieste pull con CI e le notifiche non lette del tuo server Gitea (solo lettura; serve un indirizzo di server e un token di accesso, vedi docs/GITEA.md)."
    }
  },
  "pt": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Ligar o Gitea (para o widget do Gitea)",
      "s.gitea.hint": "Só de leitura: o agente lê as suas pull requests a cada 5 minutos, apenas enquanto um widget do Gitea estiver numa página ativa, e nunca muda nada. Cole o endereço do servidor e um token de acesso: o token é só de escrita, fica neste computador e só é enviado para esse servidor, nunca para o telemóvel nem para o registo. Passo a passo: docs/GITEA.md.",
      "s.gitea.host": "Endereço do servidor",
      "s.gitea.token": "Token de acesso",
      "s.gitea.removeToken": "Remover o token guardado",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "Ative o Gitea em Definições › Geral"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "Solicitações de revisão, as suas pull requests com CI e as notificações não lidas do seu próprio servidor Gitea (só de leitura; precisa de um endereço de servidor e um token de acesso, ver docs/GITEA.md)."
    }
  },
  "pt-BR": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Conectar ao Gitea (para o widget do Gitea)",
      "s.gitea.hint": "Somente leitura: o agente lê seus pull requests a cada 5 minutos, só enquanto um widget do Gitea estiver em uma página ativada, e nunca muda nada. Cole o endereço do servidor e um token de acesso: o token é somente gravação, fica neste computador e vai só para esse servidor, nunca para o telefone nem para o log. Passo a passo: docs/GITEA.md.",
      "s.gitea.host": "Endereço do servidor",
      "s.gitea.token": "Token de acesso",
      "s.gitea.removeToken": "Remover o token salvo",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "Ative o Gitea em Configurações › Geral"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "Solicitações de revisão, seus pull requests com CI e as notificações não lidas do seu próprio servidor Gitea (somente leitura; precisa de um endereço de servidor e um token de acesso, veja docs/GITEA.md)."
    }
  },
  "ro": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Conectează Gitea (pentru widgetul Gitea)",
      "s.gitea.hint": "Doar citire: agentul îți citește pull request-urile la 5 minute, doar cât timp un widget Gitea este pe o pagină activată, și nu schimbă nimic. Lipește adresa serverului și un token de acces: tokenul poate fi doar scris, rămâne pe acest computer și merge doar la acel server, niciodată la telefon sau în jurnal. Pas cu pas: docs/GITEA.md.",
      "s.gitea.host": "Adresa serverului",
      "s.gitea.token": "Token de acces",
      "s.gitea.removeToken": "Elimină tokenul salvat",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "Activează Gitea în Setări › General"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "Cereri de review, pull request-urile tale cu CI și notificările necitite de pe serverul tău Gitea (doar citire; are nevoie de o adresă de server și un token de acces, vezi docs/GITEA.md)."
    }
  },
  "nl": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Gitea verbinden (voor de Gitea-widget)",
      "s.gitea.hint": "Alleen lezen: de agent leest je pull requests elke 5 minuten, alleen terwijl een Gitea-widget op een ingeschakelde pagina staat, en verandert nooit iets. Plak het adres van de server en een toegangstoken: het token is alleen-schrijven, blijft op deze computer en gaat alleen naar die server, nooit naar de telefoon of het logboek. Stap voor stap: docs/GITEA.md.",
      "s.gitea.host": "Serveradres",
      "s.gitea.token": "Toegangstoken",
      "s.gitea.removeToken": "Opgeslagen token verwijderen",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "Zet Gitea aan in Instellingen › Algemeen"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "Reviewverzoeken, je pull requests met CI en de ongelezen meldingen van je eigen Gitea-server (alleen lezen; heeft een serveradres en een toegangstoken nodig, zie docs/GITEA.md)."
    }
  },
  "pl": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Połącz Gitea (dla widżetu Gitea)",
      "s.gitea.hint": "Tylko do odczytu: agent czyta twoje pull requesty co 5 minut, tylko gdy widżet Gitea jest na włączonej stronie, i nigdy nic nie zmienia. Wklej adres serwera i token dostępu: token jest tylko do zapisu, zostaje na tym komputerze i trafia tylko na ten serwer, nigdy do telefonu ani do dziennika. Krok po kroku: docs/GITEA.md.",
      "s.gitea.host": "Adres serwera",
      "s.gitea.token": "Token dostępu",
      "s.gitea.removeToken": "Usuń zapisany token",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "Włącz Gitea w Ustawienia › Ogólne"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "Przegląd żądań, twoje pull requesty z CI i nieprzeczytane powiadomienia z twojego własnego serwera Gitea (tylko do odczytu; potrzebuje adresu serwera i tokenu dostępu, zob. docs/GITEA.md)."
    }
  },
  "ru": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Подключить Gitea (для виджета Gitea)",
      "s.gitea.hint": "Только чтение: агент читает ваши pull request'ы каждые 5 минут, только пока виджет Gitea включён на активной странице, и ничего не меняет. Вставьте адрес сервера и токен доступа: токен можно только записать, он остаётся на этом компьютере и уходит только на этот сервер, никогда на телефон и не в журнал. Пошагово: docs/GITEA.md.",
      "s.gitea.host": "Адрес сервера",
      "s.gitea.token": "Токен доступа",
      "s.gitea.removeToken": "Удалить сохранённый токен",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "Включите Gitea в Настройки › Общие"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "Запросы на ревью, ваши pull request'ы с CI и непрочитанные уведомления с вашего сервера Gitea (только чтение; нужен адрес сервера и токен доступа, см. docs/GITEA.md)."
    }
  },
  "el": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Σύνδεση Gitea (για το widget Gitea)",
      "s.gitea.hint": "Μόνο ανάγνωση: ο πράκτορας διαβάζει τα pull request σου κάθε 5 λεπτά, μόνο όσο ένα widget Gitea είναι σε ενεργή σελίδα, και δεν αλλάζει ποτέ τίποτα. Επικόλλησε τη διεύθυνση του διακομιστή και ένα διακριτικό πρόσβασης: το token γράφεται μόνο, μένει σε αυτόν τον υπολογιστή και πηγαίνει μόνο σε εκείνον τον διακομιστή, ποτέ στο τηλέφωνο ή στο αρχείο καταγραφής. Βήμα προς βήμα: docs/GITEA.md.",
      "s.gitea.host": "Διεύθυνση διακομιστή",
      "s.gitea.token": "Διακριτικό πρόσβασης",
      "s.gitea.removeToken": "Αφαίρεση του αποθηκευμένου token",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "Ενεργοποιήστε το Gitea στις Ρυθμίσεις › Γενικά"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "Αιτήματα για review, τα pull request σου με την κατάσταση του CI και τα μη διαβασμένα ειδοποιήσεις του δικού σου διακομιστή Gitea (μόνο ανάγνωση· χρειάζεται διεύθυνση διακομιστή και διακριτικό πρόσβασης, δες docs/GITEA.md)."
    }
  },
  "vi": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Kết nối Gitea (cho tiện ích Gitea)",
      "s.gitea.hint": "Chỉ đọc: trợ lý đọc các pull request của bạn mỗi 5 phút, chỉ khi một tiện ích Gitea nằm trên trang đang bật, và không bao giờ thay đổi gì. Dán địa chỉ máy chủ và một token truy cập: token chỉ ghi, nằm trên máy tính này và chỉ được gửi tới máy chủ đó, không bao giờ tới điện thoại hay nhật ký. Hướng dẫn từng bước: docs/GITEA.md.",
      "s.gitea.host": "Địa chỉ máy chủ",
      "s.gitea.token": "Token truy cập",
      "s.gitea.removeToken": "Xóa token đã lưu",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "Bật Gitea trong Cài đặt › Chung"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "Yêu cầu review, pull request của bạn kèm CI và thông báo chưa đọc từ máy chủ Gitea của bạn (chỉ đọc; cần địa chỉ máy chủ và token truy cập, xem docs/GITEA.md)."
    }
  },
  "zh": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "连接 Gitea（用于 Gitea 小组件）",
      "s.gitea.hint": "只读：代理每 5 分钟读取一次你的 pull request，仅当启用页面上有 Gitea 小组件时，并且从不修改任何内容。粘贴服务器地址和访问令牌：令牌只能写入，保留在此电脑上，只发送到该服务器，绝不会发送到手机或写入日志。分步说明：docs/GITEA.md。",
      "s.gitea.host": "服务器地址",
      "s.gitea.token": "访问令牌",
      "s.gitea.removeToken": "删除已保存的令牌",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "请在 设置 › 通用 中开启 Gitea"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "审查请求、带 CI 的 pull request，以及你自己 Gitea 服务器上的未读通知（只读；需要服务器地址和访问令牌，见 docs/GITEA.md）。"
    }
  },
  "ja": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Gitea を接続 (Gitea ウィジェット用)",
      "s.gitea.hint": "読み取り専用: エージェントは 5 分ごとにプルリクエストを読み取ります。Gitea ウィジェットが有効なページにあるときだけで、何ものも変更しません。サーバーのアドレスとアクセストークンを貼り付けてください。トークンは書き込み専用で、このコンピューターに留まり、そのサーバーだけに送られ、スマートフォンやログには送られません。手順: docs/GITEA.md。",
      "s.gitea.host": "サーバーアドレス",
      "s.gitea.token": "アクセストークン",
      "s.gitea.removeToken": "保存済みのトークンを削除",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "設定 › 一般 で Gitea をオンにしてください"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "レビュー要求、CI 付きのプルリクエスト、自分の Gitea サーバーの未読通知（読み取り専用。サーバーアドレスとアクセストークンが必要。docs/GITEA.md を参照）。"
    }
  },
  "ko": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Gitea 연결 (Gitea 위젯용)",
      "s.gitea.hint": "읽기 전용: 에이전트는 5분마다 풀 요청을 읽으며, Gitea 위젯이 켜진 페이지에 있을 때만 읽고 무엇도 바꾸지 않습니다. 서버 주소와 액세스 토큰을 붙여 넣으세요. 토큰은 쓰기 전용이라 이 컴퓨터에 남고 그 서버로만 전송되며, 휴대폰이나 로그로는 절대 전송되지 않습니다. 단계별 안내: docs/GITEA.md.",
      "s.gitea.host": "서버 주소",
      "s.gitea.token": "액세스 토큰",
      "s.gitea.removeToken": "저장된 토큰 삭제",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "설정 › 일반에서 Gitea를 켜세요"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "검토 요청, CI가 포함된 풀 요청, 내 Gitea 서버의 읽지 않은 알림 (읽기 전용; 서버 주소와 액세스 토큰 필요, docs/GITEA.md 참고)."
    }
  },
  "id": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Sambungkan Gitea (untuk widget Gitea)",
      "s.gitea.hint": "Hanya baca: agen membaca pull request Anda setiap 5 menit, hanya selama widget Gitea ada di halaman yang aktif, dan tidak pernah mengubah apa pun. Tempelkan alamat server dan token akses: token hanya dapat ditulis, tetap di komputer ini dan hanya dikirim ke server itu, tidak pernah ke ponsel atau log. Langkah demi langkah: docs/GITEA.md.",
      "s.gitea.host": "Alamat server",
      "s.gitea.token": "Token akses",
      "s.gitea.removeToken": "Hapus token tersimpan",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "Aktifkan Gitea di Pengaturan › Umum"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "Permintaan tinjauan, pull request Anda dengan CI, dan notifikasi belum dibaca dari server Gitea Anda sendiri (hanya baca; butuh alamat server dan token akses, lihat docs/GITEA.md)."
    }
  },
  "th": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "เชื่อมต่อ Gitea (สำหรับวิดเจ็ต Gitea)",
      "s.gitea.hint": "อ่านอย่างเดียว: เอเจนต์อ่าน pull request ของคุณทุก ๆ 5 นาที เฉพาะเมื่อมีวิดเจ็ต Gitea อยู่บนหน้าที่เปิดใช้งาน และไม่เปลี่ยนแปลงอะไรเลย วางที่อยู่ของเซิร์ฟเวอร์และโทเค็นการเข้าถึง โทเค็นเขียนได้อย่างเดียว อยู่บนคอมพิวเตอร์เครื่องนี้ และส่งไปยังเซิร์ฟเวอร์นั้นเท่านั้น ไม่ส่งไปยังโทรศัพท์หรือบันทึกเลย ทีละขั้นตอน: docs/GITEA.md",
      "s.gitea.host": "ที่อยู่เซิร์ฟเวอร์",
      "s.gitea.token": "โทเค็นการเข้าถึง",
      "s.gitea.removeToken": "ลบโทเค็นที่บันทึกไว้",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "เปิด Gitea ใน การตั้งค่า › ทั่วไป"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "คำขอตรวจสอบ การเรียกร้องของคุณกับ CI และการแจ้งเตือนที่ยังไม่ได้อ่านจากเซิร์ฟเวอร์ Gitea ของคุณ (อ่านอย่างเดียว ต้องใช้ที่อยู่เซิร์ฟเวอร์และโทเค็นการเข้าถึง ดู docs/GITEA.md)"
    }
  },
  "uk": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Підключити Gitea (для віджета Gitea)",
      "s.gitea.hint": "Лише читання: агент читає ваші pull request'и кожні 5 хвилин, тільки поки віджет Gitea увімкнено на активній сторінці, і нічого не змінює. Вставте адресу сервера й токен доступу: токен можна лише записати, він лишається на цьому комп'ютері й іде лише на той сервер, ніколи на телефон і не в журнал. Крок за кроком: docs/GITEA.md.",
      "s.gitea.host": "Адреса сервера",
      "s.gitea.token": "Токен доступу",
      "s.gitea.removeToken": "Видалити збережений токен",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "Увімкніть Gitea в Налаштування › Загальні"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "Перегляд запитів, ваші запити на звантаження з CI і непрочитані сповіщення з вашого сервера Gitea (лише читання; потрібні адреса сервера і токен доступу, див. docs/GITEA.md)."
    }
  },
  "hi": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Gitea जोड़ें (Gitea विजेट के लिए)",
      "s.gitea.hint": "केवल पढ़ने के लिए: एजेंट हर 5 मिनट में आपके pull requests पढ़ता है, केवल तभी जब कोई Gitea विजेट सक्षम पृष्ठ पर हो, और कुछ भी नहीं बदलता। सर्वर का पता और एक एक्सेस टोकन चिपकाएँ: टोकन केवल लिखा जा सकता है, यह इस कंप्यूटर पर रहता है और केवल उसी सर्वर को जाता है, कभी फ़ोन या लॉग में नहीं। चरण-दर-चरण: docs/GITEA.md.",
      "s.gitea.host": "सर्वर पता",
      "s.gitea.token": "एक्सेस टोकन",
      "s.gitea.removeToken": "सहेजा गया टोकन हटाएँ",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "सेटिंग्स › सामान्य में Gitea चालू करें"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "समीक्षा अनुरोध, CI के साथ आपके pull requests, और आपके अपने Gitea सर्वर से अपठित सूचनाएँ (केवल पढ़ने के लिए; सर्वर का पता और एक्सेस टोकन चाहिए, docs/GITEA.md देखें)।"
    }
  },
  "cs": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "Připojit Gitea (pro widget Gitea)",
      "s.gitea.hint": "Jen pro čtení: agent přečte vaše pull requesty každých 5 minut, jen když je widget Gitea na zapnuté stránce, a nikdy nic nemění. Vložte adresu serveru a přístupový token: token lze jen zapsat, zůstává na tomto počítači a jde jen na tento server, nikdy do telefonu ani do deníku. Krok za krokem: docs/GITEA.md.",
      "s.gitea.host": "Adresa serveru",
      "s.gitea.token": "Přístupový token",
      "s.gitea.removeToken": "Odebrat uložený token",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "Zapněte Gitea v Nastavení › Obecné"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "Požadavky na přezkoumání, vaše pull requesty s CI a nepřečtená oznámení z vašeho vlastního serveru Gitea (jen pro čtení; potřebuje adresu serveru a přístupový token, viz docs/GITEA.md)."
    }
  },
  "ar": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "الاتصال بـ Gitea (لعنصر Gitea)",
      "s.gitea.hint": "قراءة فقط: يقرأ الوكيل طلبات السحب الخاصة بك كل 5 دقائق، فقط عندما يكون عنصر Gitea في صفحة مفعّلة، ولا يغيّر أي شيء. الصق عنوان الخادم ورمز وصول: الرمز للكتابة فقط، يبقى على هذا الحاسوب ولا يذهب إلا إلى ذلك الخادم، لا إلى الهاتف ولا إلى السجل. خطوة بخطوة: docs/GITEA.md.",
      "s.gitea.host": "عنوان الخادم",
      "s.gitea.token": "رمز الوصول",
      "s.gitea.removeToken": "إزالة الرمز المحفوظ",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "فعّل Gitea من الإعدادات › عام"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "طلبات مراجعة، وطلبات السحب مع CI، والإشعارات غير المقروءة من خادم Gitea الخاص بك (قراءة فقط؛ يحتاج عنوان خادم ورمز وصول، راجع docs/GITEA.md)."
    }
  },
  "fa": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "اتصال Gitea (برای ویجت Gitea)",
      "s.gitea.hint": "فقط‌خواندنی: ایجنت هر ۵ دقیقه درخواست‌های ادغام شما را می‌خواند، فقط تا وقتی ویجت Gitea روی یک صفحه فعال است، و هرگز چیزی را تغییر نمی‌دهد. نشانی سرور و یک توکن دسترسی را بچسبانید: توکن فقط‌نوشتنی است، روی همین رایانه می‌ماند و فقط به همان سرور می‌رود، هرگز به گوشی یا گزارش‌ها. راهنمای گام‌به‌گام: docs/GITEA.md.",
      "s.gitea.host": "نشانی سرور",
      "s.gitea.token": "توکن دسترسی",
      "s.gitea.removeToken": "حذف توکن ذخیره‌شده",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "Gitea را در تنظیمات › عمومی روشن کنید"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "درخواست‌های بازبینی، درخواست‌های ادغام شما با وضعیت CI و اعلان‌های خوانده‌نشده از سرور Gitea خودتان (فقط‌خواندنی؛ به نشانی سرور و توکن دسترسی نیاز دارد، docs/GITEA.md را ببینید)."
    }
  },
  "zh-Hant": {
    "strings": {
      "s.gitea.title": "Gitea",
      "s.gitea.enable": "連線 Gitea（用於 Gitea 小工具）",
      "s.gitea.hint": "僅供讀取：代理每 5 分鐘讀取一次你的 pull request，只有在已啟用的頁面上有 Gitea 小工具時才會讀取，而且不會變更任何內容。貼上伺服器位址與存取權杖：權杖只能寫入，會留在這部電腦上，只會傳送到該伺服器，絕不會傳送到手機或寫入記錄。分步說明：docs/GITEA.md。",
      "s.gitea.host": "伺服器位址",
      "s.gitea.token": "存取權杖",
      "s.gitea.removeToken": "移除已儲存的權杖",
      "w.gitea.title": "Gitea",
      "w.gitea.turnOn": "請在 設定 › 一般 中開啟 Gitea"
    },
    "catalog": {
      "Gitea": "Gitea",
      "Review requests, your pull requests with CI and unread notifications from your own Gitea server (read-only; needs a server address and an access token, see docs/GITEA.md).": "審查請求、帶 CI 的 pull request，以及你自己 Gitea 伺服器上的未讀通知（僅供讀取；需要伺服器位址與存取權杖，見 docs/GITEA.md）。"
    }
  }
}));
