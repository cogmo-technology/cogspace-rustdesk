# Piloto de assistência pela Tailscale

Use o RustDesk desktop para controlar teclado e mouse, sincronizar texto da área de transferência e enviar ou receber arquivos. O computador atendido aprova a sessão e define quais permissões concede. O piloto usa o IP Tailscale do computador atendido.

Compile o cliente desktop do fork para os sistemas usados no teste. O pipeline de build do repositório fixa as versões do Flutter e da ponte Rust para cada plataforma. [Instruções de build do RustDesk](https://rustdesk.com/docs/en/dev/build/)

## Configuração

1. No computador atendido, obtenha o IP com `tailscale ip -4`. Se `tailscale ping <computador>` mostrar um relay, a sessão continua possível, com vazão e latência dependentes do caminho. [Tipos de conexão da Tailscale](https://tailscale.com/docs/reference/connection-types)
2. No build deste fork, em `RustDesk2.toml`, adicione as chaves abaixo à seção `[options]` existente. Use o arquivo de configuração da instância que atende as conexões e reinicie essa instância após a edição. Troque o IP do exemplo pelo IP do passo anterior.

   ```toml
   [options]
   direct-server = 'Y'
   direct-access-port = '21118'
   direct-access-bind-address = '100.100.100.100'
   approve-mode = 'click'
   ```

   `direct-access-bind-address` limita a escuta **do acesso direto** a um IPv4 ou IPv6 local. Se o endereço configurado estiver inválido ou a interface estiver indisponível, a porta fica fechada até que o endereço possa ser usado. Uma opção ausente recupera a escuta padrão do RustDesk em todas as interfaces. Outros modos de conexão do RustDesk têm configuração própria. Para o piloto, permita TCP 21118 na política da Tailscale somente entre os dispositivos autorizados. [Configuração do RustDesk](https://rustdesk.com/docs/en/self-host/client-configuration/advanced-settings/)

3. No computador de quem presta assistência, use o IP Tailscale como destino no RustDesk. Também é possível usar o nome MagicDNS completo com a porta, por exemplo `computador.exemplo.ts.net:21118`. Abra **Conectar** para controlar a tela e **Transferir arquivos** para abrir o gerenciador com os painéis local e remoto.

## Teste em dois computadores

1. Aceite uma sessão de tela com teclado e área de transferência liberados. Digite texto com acentos, use Tab e setas, arraste com o mouse e role em ambas as direções. Copie um texto de teste do Mac para o Windows e de volta.
2. Em **Transferir arquivos**, abra uma pasta descartável no painel remoto. Arraste um arquivo com acento no nome e uma pasta com uma subpasta vazia, a partir do Finder ou do Explorer, para o painel remoto. Confira o conteúdo e baixe o arquivo novamente. Compare o SHA-256 do original e da cópia.
3. Repita com um arquivo grande e interrompa a conexão no meio. Reconecte e confira o estado da tarefa e o SHA-256 após a retomada. Teste também a recusa de uma sessão e a de transferência de arquivos.
4. Caso o computador tenha duas interfaces, confirme a conexão na porta 21118 pelo IP Tailscale e confirme que essa mesma porta recusa conexões pelo IP de LAN.

O gerenciador de arquivos é o caminho do piloto para transferir arquivos entre sistemas. Copiar e colar arquivos diretamente no Explorer ou no Finder depende das versões e das capacidades anunciadas nos dois lados. [Opções de transferência e área de transferência do RustDesk](https://rustdesk.com/docs/en/self-host/client-configuration/advanced-settings/#enable-file-transfer)
