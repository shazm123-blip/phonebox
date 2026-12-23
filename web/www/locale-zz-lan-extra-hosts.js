// Settings › Wi-Fi & Tailscale: extra addresses offered to the phone (for a second router or NAT route).
window.PhoneBoxLocaleData = Object.assign(pbNightMerge(window.PhoneBoxLocaleData || {}, {
  "en": { "strings": { "s.wifi.extraHosts": "Extra addresses", "s.wifi.extraHostsHint": "IPv4 addresses for a second router or NAT route, offered before the detected ones (up to 6, one per line). Only private LAN and Tailscale ranges are accepted." } },
  "tr": { "strings": { "s.wifi.extraHosts": "Ek adresler", "s.wifi.extraHostsHint": "İkinci bir yönlendirici veya NAT yolu için IPv4 adresleri; algılananlardan önce sunulur (en fazla 6, her satıra bir tane). Yalnızca özel LAN ve Tailscale aralıkları kabul edilir." } },
  "de": { "strings": { "s.wifi.extraHosts": "Zusätzliche Adressen", "s.wifi.extraHostsHint": "IPv4-Adressen für einen zweiten Router oder eine NAT-Route, vor den erkannten angeboten (bis zu 6, eine pro Zeile). Nur private LAN- und Tailscale-Bereiche werden akzeptiert." } },
  "fr": { "strings": { "s.wifi.extraHosts": "Adresses supplémentaires", "s.wifi.extraHostsHint": "Adresses IPv4 pour un second routeur ou une route NAT, proposées avant celles détectées (jusqu’à 6, une par ligne). Seules les plages LAN privées et Tailscale sont acceptées." } },
  "es": { "strings": { "s.wifi.extraHosts": "Direcciones adicionales", "s.wifi.extraHostsHint": "Direcciones IPv4 para un segundo router o una ruta NAT, ofrecidas antes de las detectadas (hasta 6, una por línea). Solo se aceptan rangos de LAN privada y Tailscale." } },
  "it": { "strings": { "s.wifi.extraHosts": "Indirizzi aggiuntivi", "s.wifi.extraHostsHint": "Indirizzi IPv4 per un secondo router o un percorso NAT, offerti prima di quelli rilevati (fino a 6, uno per riga). Sono accettati solo intervalli LAN privati e Tailscale." } },
  "pt": { "strings": { "s.wifi.extraHosts": "Endereços adicionais", "s.wifi.extraHostsHint": "Endereços IPv4 para um segundo router ou uma rota NAT, oferecidos antes dos detetados (até 6, um por linha). Só são aceites intervalos de LAN privada e Tailscale." } },
  "pt-BR": { "strings": { "s.wifi.extraHosts": "Endereços adicionais", "s.wifi.extraHostsHint": "Endereços IPv4 para um segundo roteador ou uma rota NAT, oferecidos antes dos detectados (até 6, um por linha). Só são aceitas faixas de LAN privada e Tailscale." } },
  "ro": { "strings": { "s.wifi.extraHosts": "Adrese suplimentare", "s.wifi.extraHostsHint": "Adrese IPv4 pentru un al doilea router sau o rută NAT, oferite înaintea celor detectate (cel mult 6, câte una pe rând). Sunt acceptate doar intervale LAN private și Tailscale." } },
  "nl": { "strings": { "s.wifi.extraHosts": "Extra adressen", "s.wifi.extraHostsHint": "IPv4-adressen voor een tweede router of NAT-route, aangeboden vóór de gevonden adressen (maximaal 6, één per regel). Alleen privé-LAN- en Tailscale-bereiken worden geaccepteerd." } },
  "pl": { "strings": { "s.wifi.extraHosts": "Dodatkowe adresy", "s.wifi.extraHostsHint": "Adresy IPv4 dla drugiego routera lub trasy NAT, podawane przed wykrytymi (do 6, jeden w wierszu). Akceptowane są tylko prywatne zakresy LAN i Tailscale." } },
  "ru": { "strings": { "s.wifi.extraHosts": "Дополнительные адреса", "s.wifi.extraHostsHint": "Адреса IPv4 для второго роутера или маршрута через NAT, предлагаются раньше найденных (до 6, по одному в строке). Принимаются только частные диапазоны LAN и Tailscale." } },
  "el": { "strings": { "s.wifi.extraHosts": "Επιπλέον διευθύνσεις", "s.wifi.extraHostsHint": "Διευθύνσεις IPv4 για δεύτερο δρομολογητή ή διαδρομή NAT, προσφέρονται πριν από τις εντοπισμένες (έως 6, μία ανά γραμμή). Γίνονται δεκτές μόνο ιδιωτικές περιοχές LAN και Tailscale." } },
  "vi": { "strings": { "s.wifi.extraHosts": "Địa chỉ bổ sung", "s.wifi.extraHostsHint": "Địa chỉ IPv4 cho bộ định tuyến thứ hai hoặc tuyến NAT, được đưa ra trước các địa chỉ phát hiện được (tối đa 6, mỗi dòng một địa chỉ). Chỉ chấp nhận dải LAN riêng và Tailscale." } },
  "zh": { "strings": { "s.wifi.extraHosts": "额外地址", "s.wifi.extraHostsHint": "用于第二个路由器或 NAT 路由的 IPv4 地址，排在检测到的地址之前（最多 6 个，每行一个）。仅接受私有局域网和 Tailscale 地址段。" } },
  "ja": { "strings": { "s.wifi.extraHosts": "追加のアドレス", "s.wifi.extraHostsHint": "2 台目のルーターや NAT 経由の経路用の IPv4 アドレス。検出されたアドレスより先に提示されます（最大 6 個、1 行に 1 つ）。プライベート LAN と Tailscale の範囲のみ使用できます。" } },
  "ko": { "strings": { "s.wifi.extraHosts": "추가 주소", "s.wifi.extraHostsHint": "두 번째 라우터나 NAT 경로용 IPv4 주소로, 감지된 주소보다 먼저 제공됩니다(최대 6개, 한 줄에 하나). 사설 LAN 및 Tailscale 범위만 허용됩니다." } },
  "id": { "strings": { "s.wifi.extraHosts": "Alamat tambahan", "s.wifi.extraHostsHint": "Alamat IPv4 untuk router kedua atau rute NAT, ditawarkan sebelum alamat yang terdeteksi (maksimal 6, satu per baris). Hanya rentang LAN pribadi dan Tailscale yang diterima." } },
  "th": { "strings": { "s.wifi.extraHosts": "ที่อยู่เพิ่มเติม", "s.wifi.extraHostsHint": "ที่อยู่ IPv4 สำหรับเราเตอร์ตัวที่สองหรือเส้นทาง NAT จะเสนอก่อนที่อยู่ที่ตรวจพบ (สูงสุด 6 รายการ บรรทัดละหนึ่งรายการ) รับเฉพาะช่วง LAN ส่วนตัวและ Tailscale" } },
  "uk": { "strings": { "s.wifi.extraHosts": "Додаткові адреси", "s.wifi.extraHostsHint": "Адреси IPv4 для другого роутера або маршруту через NAT, пропонуються раніше за знайдені (до 6, по одній у рядку). Приймаються лише приватні діапазони LAN і Tailscale." } },
  "hi": { "strings": { "s.wifi.extraHosts": "अतिरिक्त पते", "s.wifi.extraHostsHint": "दूसरे राउटर या NAT मार्ग के लिए IPv4 पते, पहचाने गए पतों से पहले दिए जाते हैं (अधिकतम 6, हर पंक्ति में एक)। केवल निजी LAN और Tailscale रेंज स्वीकार की जाती हैं।" } },
  "cs": { "strings": { "s.wifi.extraHosts": "Další adresy", "s.wifi.extraHostsHint": "Adresy IPv4 pro druhý router nebo trasu přes NAT, nabízené před zjištěnými (nejvýše 6, jedna na řádek). Přijímají se jen soukromé rozsahy LAN a Tailscale." } },
  "ar": { "strings": { "s.wifi.extraHosts": "عناوين إضافية", "s.wifi.extraHostsHint": "عناوين IPv4 لموجّه ثانٍ أو مسار NAT، تُعرض قبل العناوين المكتشفة (حتى 6، عنوان في كل سطر). تُقبل نطاقات الشبكة المحلية الخاصة وTailscale فقط." } },
  "fa": {
    "strings": {
      "s.wifi.extraHosts": "نشانی‌های اضافی",
      "s.wifi.extraHostsHint": "نشانی‌های IPv4 برای روتر دوم یا مسیر NAT، که پیش از نشانی‌های شناسایی‌شده پیشنهاد می‌شوند (حداکثر ۶، هر کدام در یک خط). فقط بازه‌های LAN خصوصی و Tailscale پذیرفته می‌شوند."
    }
  },
  "zh-Hant": { "strings": { "s.wifi.extraHosts": "額外位址", "s.wifi.extraHostsHint": "用於第二台路由器或 NAT 路由的 IPv4 位址，排在偵測到的位址之前（最多 6 個，每行一個）。僅接受私人區域網路與 Tailscale 位址範圍。" } }
}));
